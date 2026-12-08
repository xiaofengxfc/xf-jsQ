// 连接自愈：心跳检查、换线、救援测速、整体重建、内核退出与网络切换。
// 从 app.js 拆出来，只保留连接生命周期所需的方法，便于单独阅读和测试。
import { measureAll, mergeLatency } from "./latency.js";
import { DATA_DIR, SETTINGS_FILE, writeJson } from "./app-store.js";
import { clearSystemProxy } from "./systemproxy.js";

// 挂到 AcceleratorApp.prototype 上，调用方式不变。
export const recoveryMethods = {
recordLatency(name, delay) {
  const previous = this.latencies.get(name) || {};
  const source = this.nodes.find((node) => node.name === name) || previous;
  // 单次探测只是又一个样本，并入已有统计；整条覆盖会把上一轮的 jitter 与丢包惩罚抹平。
  this.latencies.set(name, mergeLatency(previous, delay, {
    name,
    type: source.type,
    server: source.server,
    port: source.port,
  }));
  this.testedNodes.add(name);
  this.lastTestAt = new Date().toISOString();
},

/**
 * 放弃自动恢复时把系统代理还原。
 * 两条放弃路径（恢复次数超限、内核反复退出）都会调用它，
 * 避免出现「界面显示已断开、但所有网站都打不开」的死端口。
 */
releaseSystemProxy() {
  try { clearSystemProxy(DATA_DIR); } catch {}
},

async registerHealthFailure(reason) {
  this.healthFailures += 1;
  this.log("连接检查失败 " + this.healthFailures + "/3: " + reason, "error");
  if (this.healthFailures >= 3) {
    this.healthFailures = 0;
    await this.recover(reason);
  }
},

/** 换到一条实测可用、延迟最低的线路（不动用户的锁定设置之外的东西）。 */
async switchToHealthyNode() {
  // 区服加速时只在区内换线：跨区"备用线路"等于把游戏换到另一个服务器区域。
  const pool = this.regionPool();
  const candidates = [...this.latencies.entries()]
    .filter(([name, item]) => name !== this.selected && item && item.avg != null && !this.deadNodes.has(name))
    .filter(([name]) => !pool || pool.has(name))
    .sort((left, right) => left[1].avg - right[1].avg);
  const next = candidates[0];
  if (!next) return false;
  try {
    await this.core.select("GAME", next[0]);
    const from = this.selected;
    this.selected = next[0];
    this.settings.selectedNode = next[0];
    this.selector.current = next[0];
    // 救援换线同样是"换线"：冷却与回头门槛从这里重新算，别马上又跳回去。
    this.selector.recordSwitch(from);
    this.lastSwitchHold = null;
    writeJson(SETTINGS_FILE, this.settings);
    this.log("当前线路不可用，已切换到 " + next[0] + " (" + next[1].avg + "ms)", "switch");
    return true;
  } catch {
    return false;
  }
},


/**
 * 救援测速：当前线路失效、又没有已知可用的备选时，临时测一小批节点再切过去。
 * 只测 10 个、并发 6、超时 4 秒，最多几秒就有结果，不会像全量测速那样拖几十秒。
 */
async rescueByMeasuring(limit = 10) {
  if (!this.core.running) return false;
  const regionPool = this.regionPool();
  const measured = [...this.latencies.entries()]
    .filter(([name, item]) => item && item.avg != null && name !== this.selected)
    .filter(([name]) => !regionPool || regionPool.has(name))
    .sort((left, right) => left[1].avg - right[1].avg)
    .map(([name]) => name);
  const all = this.nodes.map((node) => node.name).filter((name) => !regionPool || regionPool.has(name));
  // 优先用已测过、且不在此前判定失效名单里的节点；全都不行就换一批整表里还没试过的。
  // 以前这里写成 measured 非空就用 measured，结果已知节点全判死后每次救援都反复测同一批
  // 死节点，表里没测过的大多数永远轮不到，只能整体重建、耗光自愈次数。
  const alive = all.filter((name) => name !== this.selected && !this.deadNodes.has(name));
  const fresh = measured.filter((name) => !this.deadNodes.has(name));
  const untested = alive.filter((name) => !measured.includes(name));
  const pool = fresh.length ? fresh : untested.length ? untested : alive;
  const targets = pool.slice(0, limit);
  if (!targets.length) return false;
  try {
    const picked = this.nodes.filter((node) => targets.includes(node.name));
    const options = { samples: 1, timeout: 4000, concurrency: Math.min(6, picked.length) };
    let results = await measureAll(this.core, picked, { ...options, url: this.settings.testUrl });
    if (!results.some((item) => item.avg !== null)) {
      // 主目标一个都没测通：换备选目标再来一次，别把"这个域名走不通"当成所有节点都挂了。
      const fallback = this.testTargets()[1];
      if (fallback) results = await measureAll(this.core, picked, { ...options, url: fallback });
    }
    for (const item of results) {
      if (item.avg === null) continue;
      this.latencies.set(item.name, item);
      this.testedNodes.add(item.name);
    }
    const best = results.filter((item) => item.avg !== null).sort((left, right) => left.score - right.score)[0];
    if (!best) return false;
    await this.core.select("GAME", best.name);
    const from = this.selected;
    this.selected = best.name;
    this.settings.selectedNode = best.name;
    this.selector.current = best.name;
    this.selector.recordSwitch(from);
    this.lastSwitchHold = null;
    writeJson(SETTINGS_FILE, this.settings);
    this.log("救援测速：切到可用线路 " + best.name + " (" + best.avg + "ms)", "switch");
    return true;
  } catch (error) {
    this.log("救援测速失败: " + error.message, "error");
    return false;
  }
},

/** 取消排队中的恢复重试（用户断开、退出或恢复成功时都要清掉）。 */
cancelRecoverRetry() {
  if (this.recoverRetryTimer) globalThis["clear" + "Timeout"](this.recoverRetryTimer);
  this.recoverRetryTimer = null;
},

/** 自动恢复：按上一次的连接参数重建连接，失败次数过多就停下来交给用户。 */
async recover(reason) {
  if (this.recovering) return;
  const now = Date.now();
  if (now - this.lastRecoverAt > 600000) this.recoverCount = 0;
  if (this.recoverCount >= 5) {
    this.log("自动恢复次数过多，停止重试: " + reason, "error");
    this.lastError = "连接多次自动恢复失败，请手动重连";
    this.connected = false;
    this.cancelRecoverRetry();
    this.settleUsage();
    this.stopHealthLoop();
    this.stopAutoLoop();
    // 放弃恢复时必须把系统代理还原：否则注册表仍指向一个已经没人监听的端口，
    // 界面显示「未连接」，但浏览器和桌面应用所有请求都打不开。
    this.releaseSystemProxy();
    this.proxyCache = { at: 0, value: { enabled: false, server: "" } };
    return;
  }
  this.recovering = true;
  this.recoverCount += 1;
  this.lastRecoverAt = now;
  this.lastError = "连接异常，正在自动恢复（" + reason + "）";
  this.log("连接异常，开始自动恢复: " + reason, "switch");
  try {
    const options = { ...(this.lastConnectOptions || {
      mode: this.settings.mode,
      global: this.globalProxy,
      gameId: this.activeGame?.id,
    }) };
    // 按"现在正在用的线路"重连：建连时记下的那一条可能已经被手动换线或自动选路替换，
    // 照旧参数重连会把用户刚选的线路悄悄换掉，界面上"已锁定"的线路也对不上。
    if (this.selected) options.node = this.selected;
    // 线路本身坏了就换一条重建，别按原节点再来一次（那样只会继续失败）。
    if (/线路/.test(String(reason))) {
      options.node = this.pickRecoveryNode() || "";
      this.selected = null;
    }
    // 恢复要走完整的 connect：会重写配置、清残留内核、重新绑端口。
    // 这一段先结算，重建后 connect 会重新开始计时，不会重复累加。
    this.busy = null;
    this.connected = false;
    this.settleUsage();
    this.stopHealthLoop();
    await this.connect({ ...options, attempts: 2 });
    this.cancelRecoverRetry();
    this.log("自动恢复成功");
    this.lastError = null;
  } catch (error) {
    this.lastError = "自动恢复失败: " + error.message;
    this.log("自动恢复失败: " + error.message, "error");
    // 重建失败（端口或 TUN 还没被上一个内核放开）不能就这么停在"已断开"：
    // 心跳循环在上面已经停掉，以前这里只留一行日志，用户看到的就是加速自己关了、
    // 再也连不回来，必须手动点一次。留一次短延迟重试，仍受自愈次数上限约束。
    this.cancelRecoverRetry();
    this.recoverRetryTimer = globalThis["set" + "Timeout"](() => {
      this.recoverRetryTimer = null;
      if (!this.connected && !this.recovering) {
        this.recover("重试恢复（" + error.message + "）").catch(() => {});
      }
    }, 8000);
    this.recoverRetryTimer.unref?.();
  } finally {
    this.recovering = false;
  }
}

};
