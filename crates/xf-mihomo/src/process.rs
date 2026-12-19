//! 内核进程的生命周期。
//!
//! 旧版用 `spawn` + `taskkill /PID x /T /F` 管理，还会在每次启动前用
//! `Get-CimInstance` 清理上一次异常退出留下的实例。这里同样做三件事，
//! 但都是直调：`Command` 拉起、`TerminateProcess` 结束、进程快照按可执行文件路径认残留。

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

/// 内核日志保留行数：排查「几分钟前节点突然不通」时 600 行常常已经被刷掉。
pub const MAX_LOG_LINES: usize = 1200;
const STOP_TIMEOUT: Duration = Duration::from_secs(3);

/// 全局单调递增序号：应用层据此只处理「上次之后新产生的」内核日志，
/// 不用再按内容去猜哪一行看过。
static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreLogLine {
    pub seq: u64,
    pub at: String,
    /// `core` / `info` / `error`（stderr 也归到 error）。
    pub level: String,
    pub line: String,
}

fn now_local() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0);
    // 内核日志和应用日志用同一个本地钟点（带毫秒）：以前这里写 UTC ISO，
    // 界面上的内核日志比程序日志慢 8 小时，拿两边对时间永远对不上。
    xf_core::usage::local_datetime_ms(ms)
}

/// 内核原生日志是 `time=... level=warn msg="..."` 这种格式，
/// 只把级别和正文提出来，其余前缀去掉——否则日志区里全是时间戳和字段名。
pub fn normalize_log_line(raw: &str) -> String {
    let text = raw.trim_end();
    if let Some(position) = text.find("level=") {
        let rest = &text[position + "level=".len()..];
        let mut parts = rest.splitn(2, char::is_whitespace);
        let level = parts.next().unwrap_or("").trim();
        let body = parts.next().unwrap_or("").trim();
        let body = body.strip_prefix("msg=").unwrap_or(body).trim_matches('"');
        if !level.is_empty() {
            return format!("[{level}] {body}");
        }
    }
    text.to_string()
}

pub struct CoreProcess {
    child: Child,
    pid: u32,
    started_at: Instant,
    logs: Arc<Mutex<VecDeque<CoreLogLine>>>,
}

impl CoreProcess {
    /// 用 `-d <data_dir> -f <config>` 拉起内核，stdout/stderr 全量收进环形缓冲。
    pub fn spawn(exe: &Path, data_dir: &Path, config: &Path) -> io::Result<Self> {
        let mut command = Command::new(exe);
        command
            .arg("-d")
            .arg(data_dir)
            .arg("-f")
            .arg(config)
            .current_dir(data_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // 进程对象被丢弃时兜底结束子进程，避免退出路径漏掉 stop 留下野内核。
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            // CREATE_NO_WINDOW：GUI 程序拉起控制台程序时不要闪一个黑窗。
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "启动内核失败：{}（数据目录 {}，配置 {}）: {error}",
                    exe.display(),
                    data_dir.display(),
                    config.display()
                ),
            )
        })?;
        let pid = child.id().unwrap_or(0);
        let logs = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_LOG_LINES)));
        // 内核日志同时落盘到 `<data>/core.log`：界面里只有最近 600 行，
        // 用户报问题时往往需要更早的上下文。
        let log_file = data_dir.join("core.log");
        if let Some(stdout) = child.stdout.take() {
            collect(stdout, logs.clone(), "core", log_file.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            collect(stderr, logs.clone(), "stderr", log_file);
        }
        Ok(Self {
            child,
            pid,
            started_at: Instant::now(),
            logs,
        })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn started_at(&self) -> Instant {
        self.started_at
    }

    /// 进程是否还活着（顺手回收僵尸进程）。
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn logs(&self) -> Vec<CoreLogLine> {
        match self.logs.lock() {
            Ok(guard) => guard.iter().cloned().collect(),
            Err(poisoned) => poisoned.into_inner().iter().cloned().collect(),
        }
    }

    /// 只取序号大于 `seq` 的新日志：应用层每拍核对数据面错误时不必复制整个环形缓冲。
    pub fn logs_since(&self, seq: u64) -> Vec<CoreLogLine> {
        match self.logs.lock() {
            Ok(guard) => guard
                .iter()
                .filter(|item| item.seq > seq)
                .cloned()
                .collect(),
            Err(poisoned) => poisoned
                .into_inner()
                .iter()
                .filter(|item| item.seq > seq)
                .cloned()
                .collect(),
        }
    }

    pub fn push_log(&self, level: &str, line: &str) {
        let at = now_local();
        push_into_at(&self.logs, level, line, &at);
    }

    /// 结束内核。先尝试强制结束，再等最多 3 秒回收句柄。
    pub async fn stop(&mut self) -> io::Result<()> {
        // 内核不拉子进程，不需要 taskkill /T 的整棵树语义。
        //
        // 只对还活着的进程发 TerminateProcess：内核崩溃后自愈路径也会走到这里，
        // 那时 PID 可能已经被系统复用，按旧 PID 再杀一次会误伤无关进程。
        if matches!(self.child.try_wait(), Ok(None)) {
            xf_win::processes::terminate(self.pid);
        }
        let waited = tokio::time::timeout(STOP_TIMEOUT, self.child.wait()).await;
        if waited.is_err() {
            let _ = self.child.start_kill();
        }
        Ok(())
    }
}

fn collect<R>(
    reader: R,
    logs: Arc<Mutex<VecDeque<CoreLogLine>>>,
    level: &'static str,
    log_file: PathBuf,
) where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut lines = BufReader::new(reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let text = normalize_log_line(&line);
            if text.is_empty() {
                continue;
            }
            let level = if level == "stderr" { "error" } else { "core" };
            let at = now_local();
            push_into_at(&logs, level, &text, &at);
            // 落盘带上本地时间戳：core.log 定位问题时常常要和应用日志按时间对齐。
            xf_core::logging::log_line(
                &log_file,
                &format!("[{at}] {text}"),
                xf_core::logging::DEFAULT_MAX_BYTES,
            );
        }
    });
}

fn push_into_at(logs: &Arc<Mutex<VecDeque<CoreLogLine>>>, level: &str, line: &str, at: &str) {
    let entry = CoreLogLine {
        seq: NEXT_SEQ.fetch_add(1, Ordering::SeqCst),
        at: at.to_string(),
        level: level.to_string(),
        line: line.to_string(),
    };
    let mut guard = match logs.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if guard.len() >= MAX_LOG_LINES {
        guard.pop_front();
    }
    guard.push_back(entry);
}

/// 结束上一次异常退出留下的内核。
///
/// 只认可执行文件路径与本程序内核完全一致的那个实例：按镜像名清会把用户另外装的
/// Mihomo/Clash 客户端一起杀掉，那些进程恰好也叫 `mihomo.exe`。
pub fn reap_stale(exe: &Path, keep_pid: Option<u32>) -> Vec<u32> {
    let wanted = exe.to_string_lossy().to_lowercase();
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut killed = Vec::new();
    for item in xf_win::processes::snapshot() {
        if item.pid == 0 || item.path.is_empty() {
            continue;
        }
        if item.path.to_lowercase() != wanted {
            continue;
        }
        if Some(item.pid) == keep_pid {
            continue;
        }
        if xf_win::processes::terminate(item.pid) {
            killed.push(item.pid);
        }
    }
    killed
}

/// 内核目录里的配置文件路径。
pub fn config_path(data_dir: &Path) -> PathBuf {
    data_dir.join("config.yaml")
}
