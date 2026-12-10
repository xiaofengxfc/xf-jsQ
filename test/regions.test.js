import test from "node:test";
import "./setup.mjs";
import assert from "node:assert/strict";
import {
  nodeRegion, nodeRegionLabel, regionCandidates, regionPlan, gameRegionsFor, pickRegion,
  nodeInRegion, normalizeRegion, NODE_REGION_PRESETS,
  isGlobalInstallPath, isIntlRegion, defaultRegionId,
} from "../shared/server-regions.js";
import { SERVER_REGION_DATA } from "../shared/server-regions.js";
import { buildMihomoConfig, regionFirst } from "../src/config.js";
import { pickListHtml } from "../shared/game-library.js";
import { AcceleratorApp } from "../src/app.js";
import { gameLibraryMethods } from "../src/app-games.js";
import { catalogEntry, getGame } from "../src/games.js";

const node = (name, extra = {}) => ({ name, type: "trojan", server: "example.com", port: 443, ...extra });

/** 不碰磁盘/内核的轻量实例：与 test/stability.test.js 同一套做法，只测区服相关的判定。 */
function makeApp(overrides = {}) {
  const app = Object.create(AcceleratorApp.prototype);
  return Object.assign(app, {
    settings: { steamPath: "", gamePaths: {}, gameRegions: {} },
    nodes: [node("香港 01"), node("日本东京 02"), node("美国洛杉矶 03")],
    latencies: new Map([["香港 01", { avg: 70 }], ["日本东京 02", { avg: 90 }], ["美国洛杉矶 03", { avg: 150 }]]),
    deadNodes: new Map(),
    testedNodes: new Set(),
    selected: null,
    activeRegion: null,
    activeRegionMode: "",
    activeRegionNodes: [],
    events: [],
    busy: null,
    warming: false,
    log(line) { this.events.push(String(line)); },
  }, overrides);
}

test("节点出口区域按名字识别，国籍旗帜与中英文写法都认", () => {
  assert.equal(nodeRegion(node("🇭🇰 香港 01")), "hk");
  assert.equal(nodeRegion(node("香港 IEPL-01")), "hk");
  assert.equal(nodeRegion(node("JP-东京-02")), "jp");
  assert.equal(nodeRegion(node("日本大阪")), "jp");
  assert.equal(nodeRegion(node("新加坡 狮城 03")), "sg");
  assert.equal(nodeRegion(node("US-LA-01")), "us");
  assert.equal(nodeRegion(node("\u{1F1FA}\u{1F1F8} 洛杉矶 02")), "us");
  assert.equal(nodeRegion(node("首尔 01")), "kr");
  assert.equal(nodeRegion(node("法兰克福 DE-01")), "de");
  assert.equal(nodeRegion(node("江苏移动中转")), "cn");
});

test("中转链路按最后一个区域判定（入口在前、出口在后）", () => {
  assert.equal(nodeRegion(node("香港中转 日本")), "jp");
  assert.equal(nodeRegion(node("沪日 IEPL")), "jp");
  assert.equal(nodeRegion(node("深港 01")), "hk");
});

test("认不出区域的节点返回空字符串，不会被算进任何区服", () => {
  assert.equal(nodeRegion(node("节点 01")), "");
  assert.equal(nodeRegion(null), "");
  assert.equal(nodeRegionLabel(""), "");
  assert.equal(nodeRegionLabel("hk"), "香港");
});

test("CN2 这类线路代号不能被当成国内出口", () => {
  // CN2 GIA 多半落在洛杉矶，按 "cn" 认会把美国节点算成国服线路。
  assert.notEqual(nodeRegion(node("CN2 GIA 洛杉矶")), "cn");
  assert.equal(nodeRegion(node("CN2 GIA 洛杉矶")), "us");
  // 但 "CN 中转 / CN-01" 是真正的国内出口。
  assert.equal(nodeRegion(node("CN 中转 01")), "cn");
  assert.equal(nodeRegion(node("CN-01 回国")), "cn");
});

test("区服候选节点按预设优先级排序，同一优先级保持订阅顺序", () => {
  const nodes = [
    node("美国洛杉矶 01"),
    node("新加坡 01"),
    node("日本东京 01"),
    node("台北 01"),
    node("香港 01"),
    node("香港 02"),
    node("首尔 01"),
  ];
  const asia = { id: "asia", name: "亚服", target: "asia", domains: [] };
  assert.deepEqual(regionCandidates(asia, nodes).map((item) => item.name), [
    "香港 01", "香港 02", "台北 01", "日本东京 01", "首尔 01", "新加坡 01",
  ]);
});

test("区服方案：区内有节点→只在区内选；亚洲服没节点→借用现有节点；国服没国内节点→直连", () => {
  const nodes = [node("香港 01"), node("美国洛杉矶 01")];
  assert.deepEqual(regionPlan({ id: "asia", target: "asia" }, nodes), {
    mode: "node", candidates: ["香港 01"], targets: NODE_REGION_PRESETS.asia,
  });
  assert.equal(regionPlan({ id: "eu", target: "eu" }, nodes).mode, "fallback");
  // 国服没有国内节点时不能"绕去香港"：直连才是加速器的做法。
  assert.equal(regionPlan({ id: "cn", target: "cn" }, nodes).mode, "direct");
  // 没有区服概念的游戏：不限制节点。
  assert.deepEqual(regionPlan(null, nodes), { mode: "auto", candidates: [], targets: [] });
});

test("nodeInRegion：没有区服约束时一律算本区", () => {
  assert.equal(nodeInRegion({ region: "hk" }, { id: "asia", target: "asia" }), true);
  assert.equal(nodeInRegion({ region: "us" }, { id: "asia", target: "asia" }), false);
  assert.equal(nodeInRegion({ region: "us" }, { id: "auto", target: "auto" }), true);
  assert.equal(nodeInRegion({ name: "香港 01" }, { id: "asia", target: "asia" }), true);
});

test("区服表覆盖多区服游戏与只在国内发行的游戏", () => {
  const genshin = gameRegionsFor("genshin");
  assert.deepEqual(genshin.map((item) => item.id), ["cn", "asia", "na", "eu"]);
  assert.ok(genshin[0].domains.includes("mihoyo.com"), "国服域名");
  assert.ok(genshin[1].domains.includes("hoyoverse.com"), "国际服域名");
  assert.ok(!genshin[0].domains.includes("hoyoverse.com"), "国服不该带上国际服域名");

  const lol = gameRegionsFor("lol");
  assert.deepEqual(lol.map((item) => item.id), ["cn", "tw", "kr", "na", "eu"]);

  const crossfire = gameRegionsFor("crossfire");
  assert.deepEqual(crossfire, [{ id: "cn", name: "国服", target: "cn", domains: [] }]);

  // 单机/社区服游戏没有区服概念：界面就不显示区服选择。
  assert.deepEqual(gameRegionsFor("eldenring"), []);
  assert.deepEqual(gameRegionsFor("steam"), []);
});

test("超级动物大逃杀：按游戏内四个分区（AS/NA/EU/SA）加速，没有国服", () => {
  const regions = gameRegionsFor("superanimalroyale");
  assert.deepEqual(regions.map((item) => item.id), ["asia", "na", "eu", "sa"]);
  assert.deepEqual(regions.map((item) => item.target), ["asia", "na", "eu", "br"]);
  assert.equal(pickRegion(regions, "").id, "asia", "默认亚服");
  // 游戏没有国服：多一个 target=cn 的条目会让国区玩家被判定成「无需加速」而拦住建连。
  assert.ok(!regions.some((item) => item.target === "cn"));
  // 清单里认得出这款游戏，界面才会去取区服方案。
  const entry = catalogEntry(getGame("superanimalroyale"), 0, null, {});
  assert.deepEqual(entry.regions.map((item) => item.id), ["asia", "na", "eu", "sa"]);
});

test("清单里带 regions 的游戏也能用（为清单生成留的通道）", () => {
  const game = { id: "custom", regions: [{ id: "sea", name: "东南亚服", target: "sea", domains: ["Example.COM", "bad domain"] }] };
  assert.deepEqual(gameRegionsFor("custom", game), [{ id: "sea", name: "东南亚服", target: "sea", domains: ["example.com"] }]);
});

test("记住的区服失效时回退到默认区服（列表第一项）", () => {
  const regions = gameRegionsFor("pubg");
  assert.equal(pickRegion(regions, "na").id, "na");
  assert.equal(pickRegion(regions, "不存在的服").id, "asia", "回退到列表第一项");
  assert.equal(pickRegion([], "na"), null);
});

test("normalizeRegion 丢掉不合法数据，target 不认识就退回 auto", () => {
  assert.equal(normalizeRegion(null), null);
  assert.equal(normalizeRegion({ name: "没有 id" }), null);
  const region = normalizeRegion({ id: "asia", name: "", target: "火星", domains: ["a.com", "a.com", " "] });
  assert.deepEqual(region, { id: "asia", name: "asia", target: "auto", domains: ["a.com"] });
});

test("区域优先顺序只重排不增删，区服外的节点仍然可选", () => {
  assert.deepEqual(regionFirst(["A", "B", "C"], ["C", "A", "Z"]), ["C", "A", "B"]);
  assert.deepEqual(regionFirst(["A", "B"], []), ["A", "B"]);
});

test("GAME 组把区内节点排前面，区外节点仍在列表里", () => {
  const nodes = [
    { name: "美国", type: "trojan", server: "1.1.1.1", port: 443, proxy: { name: "美国", type: "trojan", server: "1.1.1.1", port: 443, password: "x" } },
    { name: "香港", type: "trojan", server: "2.2.2.2", port: 443, proxy: { name: "香港", type: "trojan", server: "2.2.2.2", port: 443, password: "x" } },
  ];
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { secret: "s", regionNodes: ["香港"] } });
  const game = config["proxy-groups"].find((group) => group.name === "GAME");
  assert.deepEqual(game.proxies, ["AUTO", "香港", "美国"]);
});

test("区服的域名并进分流规则：只走该区服的规则，不串到别的服", () => {
  const nodes = [{ name: "香港", type: "trojan", server: "2.2.2.2", port: 443, proxy: { name: "香港", type: "trojan", server: "2.2.2.2", port: 443, password: "x" } }];
  const profile = { id: "genshin", name: "原神", processes: ["GenshinImpact.exe"], domains: ["hoyoverse.com", "hoyolab.com"] };
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { profile, secret: "s" } });
  assert.ok(config.rules.includes("DOMAIN-SUFFIX,hoyoverse.com,GAME"));
  assert.ok(config.rules.includes("PROCESS-NAME,GenshinImpact.exe,GAME"));
  assert.equal(config.rules.at(-1), "MATCH,DIRECT");
});

test("节点选择弹窗：区内节点排前面，区外节点标注「非本区」", () => {
  const status = {
    selected: "美国节点",
    region: { id: "asia", name: "亚服", target: "asia", mode: "node", nodes: 1 },
    nodes: [
      { name: "美国节点", type: "vless", server: "us.example.com", region: "us", tested: true, latency: { avg: 90 } },
      { name: "香港节点", type: "vless", server: "hk.example.com", region: "hk", tested: true, latency: { avg: 180 } },
    ],
  };
  const html = pickListHtml(status);
  assert.ok(html.indexOf("香港节点") < html.indexOf("美国节点"), "区内节点排前面，哪怕延迟更高");
  assert.match(html, /非本区/);
  assert.match(html, /香港/);
});

test("/api/games/regions 的数据：区服方案 + 区内线路数 + 记住的区服", () => {
  const app = makeApp({ settings: { steamPath: "", gamePaths: {}, gameRegions: { genshin: "na" } } });
  const options = gameLibraryMethods.gameRegionOptions.call(app, "genshin");
  assert.equal(options.gameId, "genshin");
  assert.equal(options.selected, "na", "上次选的美服要记住");
  const byMode = Object.fromEntries(options.regions.map((item) => [item.id, item]));
  assert.equal(byMode.cn.mode, "direct", "国服没有国内节点 → 直连");
  assert.equal(byMode.asia.mode, "node");
  assert.equal(byMode.asia.nodes, 2, "香港 + 日本都属于亚服候选");
  assert.equal(byMode.na.nodes, 1);
  assert.equal(byMode.eu.mode, "fallback", "没有欧洲节点 → 借用现有节点");
});

test("区服候选池：按区服加速时自动选路只在区内节点里挑", () => {
  const app = makeApp();
  assert.equal(app.regionPool(), null, "没有区服约束时全表可选");
  app.activeRegion = { id: "asia", name: "亚服", target: "asia" };
  app.activeRegionMode = "node";
  app.activeRegionNodes = ["香港 01", "日本东京 02"];
  assert.deepEqual([...app.regionPool()], ["香港 01", "日本东京 02"]);
  const pool = app.nodes.filter((item) => app.regionPool().has(item.name));
  assert.equal(app.fastestNodeName(pool), "香港 01", "区内最快的是香港，不是全表");
});

test("区服失效节点换线不跨区：区内没有别的线路时交回上层重建", async () => {
  const app = makeApp();
  app.activeRegion = { id: "kr", name: "韩服", target: "kr" };
  app.activeRegionMode = "node";
  app.activeRegionNodes = ["日本东京 02"];
  app.selected = "日本东京 02";
  app.latencies = new Map([["日本东京 02", { avg: 90 }], ["香港 01", { avg: 60 }]]);
  app.core = { select: async () => { throw new Error("不该切到区外节点"); } };
  assert.equal(await app.switchToHealthyNode(), false, "区外节点再快也不切");
});

test("游戏列表条目带上区服：界面靠它决定要不要取线路数", () => {
  const pubg = catalogEntry(getGame("pubg"), 0, null, {});
  assert.deepEqual(pubg.regions.map((item) => item.id), ["asia", "sea", "na", "eu"]);
  assert.equal(pubg.regions[0].domains, undefined, "列表接口不该带区服域名");
  assert.deepEqual(catalogEntry(getGame("eldenring"), 1, null, {}).regions, [], "单机游戏没有区服");
});

test("国际客户端按安装路径认：HoYoPlay 装的是国际服，米哈游启动器装的是国服", () => {
  assert.equal(isGlobalInstallPath("D:\\Game\\HoYoPlay\\games\\ZenlessZoneZero Game\\ZenlessZoneZero.exe"), true);
  assert.equal(isGlobalInstallPath("D:\\Game\\HoYoPlay\\1.20.1.392\\ico\\nap_global.ico"), true);
  assert.equal(isGlobalInstallPath("C:\\Program Files\\miHoYo Launcher\\games\\ZenlessZoneZero Game\\ZenlessZoneZero.exe"), false);
  assert.equal(isGlobalInstallPath("D:\\游戏\\米哈游启动器\\绝区零\\ZenlessZoneZero.exe"), false);
  assert.equal(isGlobalInstallPath("D:\\SteamLibrary\\steamapps\\common\\CS2\\game\\bin\\win64\\cs2.exe"), false);
  assert.equal(isGlobalInstallPath(""), false);
  assert.equal(isIntlRegion({ id: "asia", name: "国际服 · 亚服" }), true);
  assert.equal(isIntlRegion({ id: "cn", name: "国服" }), false);
});

test("没存过区服时：国际客户端默认国际服，国服客户端仍默认国服", () => {
  const zzz = gameRegionsFor("zzz");
  assert.equal(defaultRegionId(zzz), "cn", "国服客户端默认国服");
  assert.equal(defaultRegionId(zzz, { globalInstall: true }), "asia", "国际客户端默认亚服，不能落在国服·直连上");
  assert.equal(defaultRegionId([{ id: "cn", name: "国服" }], { globalInstall: true }), "cn", "没有国际服条目时照旧");
  assert.equal(defaultRegionId([], { globalInstall: true }), "");
});

test("/api/games/regions 对国际客户端默认选国际服（绝区零国际服）", () => {
  const app = makeApp({
    settings: { steamPath: "", gamePaths: {}, gameRegions: {} },
    gamesCache: {
      games: [{ id: "zzz", detectedPath: "D:\\Game\\HoYoPlay\\games\\ZenlessZoneZero Game\\ZenlessZoneZero.exe" }],
    },
  });
  const intl = gameLibraryMethods.gameRegionOptions.call(app, "zzz");
  assert.equal(intl.selected, "asia");
  app.gamesCache = {
    games: [{ id: "zzz", detectedPath: "C:\\Program Files\\miHoYo Launcher\\games\\ZenlessZoneZero Game\\ZenlessZoneZero.exe" }],
  };
  assert.equal(gameLibraryMethods.gameRegionOptions.call(app, "zzz").selected, "cn", "国服客户端默认国服");
  // 用户自己选过就以记住的为准，不被默认值覆盖。
  app.settings.gameRegions = { zzz: "eu" };
  assert.equal(gameLibraryMethods.gameRegionOptions.call(app, "zzz").selected, "eu");
});

test("手游 id 也在区服表里（手机端和电脑端共用一张表）", () => {
  const androidIds = [
    "genshin", "starrail", "zzz", "honkai3", "wuthering", "punishing", "snowbreak", "towerfantasy",
    "lolm", "pubgm", "pubgm_global", "codm", "identityv", "cfm", "dnfm", "qqspeedm", "delta_m",
    "honorofkings", "naraka_m", "mlbb", "aov", "freefire", "farlight", "mahjong", "brawlstars",
    "clashroyale", "knivesout",
  ];
  for (const id of androidIds) {
    assert.ok(gameRegionsFor(id).length > 0, id + " 没有区服条目，手机端会看不到区服选择");
  }
});

test("导给手机端的区服表（Kotlin 读的 regions.json）能复现同样的区域判定", () => {
  // Kotlin 侧只拿得到这份 dump 的正则和区服表，这里按它的规矩重算一遍：
  // 结果必须和 nodeRegion 一致，否则手机端会把节点算到别的区域去。
  const dumpRegion = (name) => {
    const text = String(name).toLowerCase();
    let found = "";
    for (const rule of SERVER_REGION_DATA.rules) {
      if (new RegExp(rule.pattern).test(text)) found = rule.code;
    }
    return found;
  };
  const samples = [
    "香港 01", "日本东京 02", "沪日 IEPL", "美国洛杉矶 03", "CN2 GIA 洛杉矶",
    "CN 中转 01", "新加坡 03", "法兰克福 DE-01", "节点 01",
  ];
  for (const name of samples) {
    assert.equal(dumpRegion(name), nodeRegion({ name }), name + " 的手机端判定与电脑端不一致");
  }
  // 手机端的区服表也要和运行时一致：同一款游戏、同一套候选。
  const genshin = SERVER_REGION_DATA.games.genshin;
  assert.deepEqual(genshin.map((item) => item.id), gameRegionsFor("genshin").map((item) => item.id));
  assert.deepEqual(SERVER_REGION_DATA.presets.asia, NODE_REGION_PRESETS.asia);
});

test("国服区服没有国内节点：连接直接拦下并说明无需加速", async () => {
  const app = makeApp();
  await assert.rejects(
    () => app.connectOnce({ gameId: "lol", mode: "system", region: "cn" }),
    (error) => error.code === "REGION_DIRECT" && /无需加速/.test(error.message),
  );
  assert.equal(app.busy, null, "拦下之后不能把 busy 锁留着");
  assert.equal(app.activeGame, undefined, "没有真的建连，不该记成正在加速的游戏");
});
