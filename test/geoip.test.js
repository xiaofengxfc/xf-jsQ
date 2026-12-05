import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { ensureGeoData, isGeoRule, MihomoCore } from "../src/core.js";

/** 造一个结构上"像" metadb 的假文件：长度过线 + 尾部有 MaxMind 标记。 */
function fakeDatabase(size = 1200000) {
  const buffer = Buffer.alloc(size, 7);
  buffer.write("MaxMind.com", size - 64, "latin1");
  return buffer;
}

function tempDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), "xf-geo-"));
}

/** 临时接管全局 fetch：测试里既不能碰真网络，也要能控制每个镜像的成败。 */
async function withFetch(handler, run) {
  const original = globalThis.fetch;
  const calls = [];
  globalThis.fetch = async (url, options) => {
    calls.push(String(url));
    return handler(String(url), options);
  };
  try {
    await run(calls);
  } finally {
    globalThis.fetch = original;
  }
}

function ok(buffer) {
  return { ok: true, status: 200, arrayBuffer: async () => buffer };
}

test("GEOIP 规则才需要 GeoIP 数据库，其他规则不受影响", () => {
  assert.equal(isGeoRule("GEOIP,CN,DIRECT"), true);
  assert.equal(isGeoRule("  geoip,cn,DIRECT"), true);
  assert.equal(isGeoRule("IP-CIDR,10.0.0.0/8,DIRECT,no-resolve"), false);
  assert.equal(isGeoRule("MATCH,GAME"), false);
  assert.equal(isGeoRule(undefined), false);
});

test("已有完好的数据库时直接用，不再走网络", async () => {
  const dir = tempDir();
  fs.writeFileSync(path.join(dir, "geoip.metadb"), fakeDatabase());
  await withFetch(() => { throw new Error("不该发起下载"); }, async (calls) => {
    const file = await ensureGeoData(dir, () => {});
    assert.equal(file, path.join(dir, "geoip.metadb"));
    assert.equal(calls.length, 0);
  });
});

test("数据库文件被写坏（够大但不是 mmdb）时重新下载，而不是继续拿坏文件启动内核", async () => {
  const dir = tempDir();
  const target = path.join(dir, "geoip.metadb");
  fs.writeFileSync(target, Buffer.alloc(1200000, 0));
  const good = fakeDatabase();
  await withFetch(() => ok(good), async (calls) => {
    await ensureGeoData(dir, () => {});
    assert.ok(calls.length > 0, "坏文件必须触发下载");
    assert.deepEqual(fs.readFileSync(target), good);
  });
});

test("某个镜像失败时换下一个，最终能拿到数据库", async () => {
  const dir = tempDir();
  const good = fakeDatabase();
  const dead = "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geoip.metadb";
  await withFetch((url) => {
    if (url === dead) throw new Error("fetch failed");
    return ok(good);
  }, async (calls) => {
    const file = await ensureGeoData(dir, () => {});
    assert.ok(calls.includes(dead), "应该真的试过排在前面的镜像");
    assert.equal(fs.statSync(file).size, good.length);
  });
});

test("排在前面的镜像一直挂着不动时，后面错开的镜像能先拿到结果（国内被墙的常见表现）", async () => {
  const dir = tempDir();
  const good = fakeDatabase();
  const hanging = "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geoip.metadb";
  const started = Date.now();
  await withFetch((url) => {
    if (url === hanging) return new Promise(() => {});
    return ok(good);
  }, async () => {
    const file = await ensureGeoData(dir, () => {});
    assert.equal(fs.statSync(file).size, good.length);
  });
  const elapsed = Date.now() - started;
  assert.ok(elapsed < 6000, "不能等第一个镜像的完整超时，错开后由下一个镜像接管（实际 " + elapsed + "ms）");
});

test("镜像返回错误页（HTTP 200 但不是数据库）不算成功", async () => {
  const dir = tempDir();
  await withFetch(() => ok(Buffer.from("<html>rate limited</html>")), async () => {
    await assert.rejects(() => ensureGeoData(dir, () => {}), /所有镜像都下载失败/);
    assert.equal(fs.existsSync(path.join(dir, "geoip.metadb")), false);
    assert.equal(fs.existsSync(path.join(dir, "geoip.metadb.part")), false, "失败后不能留下半个库");
  });
});

test("全部镜像失败时抛出可读错误，交给上层降级", async () => {
  const dir = tempDir();
  await withFetch(() => { throw new Error("ENOTFOUND"); }, async () => {
    await assert.rejects(() => ensureGeoData(dir, () => {}), /所有镜像都下载失败/);
  });
});

test("全局代理下载失败后摘掉 GEOIP 规则，让内核照样能起来", async () => {
  const dir = tempDir();
  const core = new MihomoCore({ dataDir: dir });
  const config = {
    rules: ["IP-CIDR,10.0.0.0/8,DIRECT,no-resolve", "GEOIP,CN,DIRECT", "MATCH,GAME"],
  };
  await withFetch(() => { throw new Error("网络不可达"); }, async () => {
    await core.prepareGeoRules(config, {});
  });
  assert.deepEqual(config.rules, ["IP-CIDR,10.0.0.0/8,DIRECT,no-resolve", "MATCH,GAME"]);
  assert.ok(core.geoRetryAt > Date.now(), "失败后要进冷却，避免每次连接都重试一遍全部镜像");
  assert.ok(core.logs.some((entry) => entry.line.includes("国内直连分流")), "要在日志里说清楚降级了什么");
});

test("冷却期内不再重复下载，连接不会被反复拖慢", async () => {
  const dir = tempDir();
  const core = new MihomoCore({ dataDir: dir });
  const config = { rules: ["GEOIP,CN,DIRECT", "MATCH,GAME"] };
  await withFetch(() => { throw new Error("网络不可达"); }, async () => {
    await core.prepareGeoRules(config, {});
  });
  await withFetch(() => { throw new Error("不该再下载"); }, async (calls) => {
    const again = { rules: ["GEOIP,CN,DIRECT", "MATCH,GAME"] };
    await core.prepareGeoRules(again, {});
    assert.equal(calls.length, 0);
    assert.deepEqual(again.rules, ["MATCH,GAME"]);
  });
});

test("不需要 GEOIP 的配置（游戏页/测速）根本不去下载数据库", async () => {
  const dir = tempDir();
  const core = new MihomoCore({ dataDir: dir });
  const config = { rules: ["PROCESS-NAME,game.exe,GAME", "MATCH,DIRECT"] };
  await withFetch(() => { throw new Error("不该下载"); }, async (calls) => {
    await core.prepareGeoRules(config, {});
    assert.equal(calls.length, 0);
  });
  assert.deepEqual(config.rules, ["PROCESS-NAME,game.exe,GAME", "MATCH,DIRECT"]);
});

test("下载成功后规则原样保留，并清掉冷却", async () => {
  const dir = tempDir();
  const core = new MihomoCore({ dataDir: dir });
  core.geoRetryAt = Date.now() - 1;
  const config = { rules: ["GEOIP,CN,DIRECT", "MATCH,GAME"] };
  await withFetch(() => ok(fakeDatabase()), async () => {
    await core.prepareGeoRules(config, {});
  });
  assert.deepEqual(config.rules, ["GEOIP,CN,DIRECT", "MATCH,GAME"]);
  assert.equal(core.geoRetryAt, 0);
  assert.ok(fs.existsSync(path.join(dir, "geoip.metadb")));
});

test("内核已经判定库加载不了时（geoDropped）不再尝试下载", async () => {
  const dir = tempDir();
  const core = new MihomoCore({ dataDir: dir });
  const config = { rules: ["GEOIP,CN,DIRECT", "MATCH,GAME"] };
  await withFetch(() => { throw new Error("不该下载"); }, async (calls) => {
    await core.prepareGeoRules(config, { geoDropped: true });
    assert.equal(calls.length, 0);
  });
  assert.deepEqual(config.rules, ["MATCH,GAME"]);
});
