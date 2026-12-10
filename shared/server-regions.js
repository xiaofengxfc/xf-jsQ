// 区服模型：游戏服务器在哪，就用哪里的出口节点。加速器和梯子的区别就在这：
// 梯子永远是「哪条线路快就用哪条」，加速器先认区服，再在区服对应的节点里选最快的一条。
// 这里只放纯函数与数据：电脑端 src/ 直接 import，手机端由 npm run sync-shared 复制副本。

/**
 * 节点出口区域：订阅里的节点名是唯一可靠的线索。
 * 不能按 server/IP 判：同一机场几十个节点常常共用同一个 CDN 入口域名和 IP，
 * 只有名字里的「香港 / 日本 / 洛杉矶」这类字样能区分出口在哪。
 */
const NODE_REGION_WORDS = [
  // 不写 "cn" 缩写：机场里 "CN2 GIA / CN2 GT" 是回国优化线路的代号，很多其实落在美国，
  // 按 "cn" 判会把洛杉矶节点当成国内节点。
  ["cn", ["中国", "国内", "回国", "上海", "北京", "广州", "深圳", "杭州", "南京", "苏州", "成都", "重庆", "武汉", "长沙", "青岛", "天津", "厦门", "福州", "合肥", "郑州", "西安", "沈阳", "大连", "济南", "南宁", "昆明", "宁波", "无锡", "江苏", "浙江", "广东"]],
  // 「深港 / 沪港 / 京港」是入口在上海、出口在香港的中转节点，出口按香港算。
  ["hk", ["香港", "深港", "沪港", "京港", "穗港", "广港", "港", "hong kong", "hongkong", "hk", "hkg", "🇭🇰"]],
  ["tw", ["台湾", "台灣", "台北", "新北", "台服", "taiwan", "tw", "tpe", "🇹🇼"]],
  ["jp", ["日本", "东京", "大阪", "名古屋", "埼玉", "茨城", "沪日", "日服", "japan", "tokyo", "osaka", "jp", "nrt", "🇯🇵"]],
  ["kr", ["韩国", "韓國", "首尔", "仁川", "韩服", "韩", "korea", "seoul", "kr", "icn", "🇰🇷"]],
  ["sg", ["新加坡", "狮城", "獅城", "singapore", "sg", "sgp", "🇸🇬"]],
  ["my", ["马来西亚", "馬來西亞", "吉隆坡", "malaysia", "my", "🇲🇾"]],
  ["th", ["泰国", "泰國", "曼谷", "thailand", "th", "🇹🇭"]],
  ["vn", ["越南", "河内", "胡志明", "vietnam", "vn", "🇻🇳"]],
  ["id", ["印尼", "印度尼西亚", "雅加达", "indonesia", "id", "🇮🇩"]],
  ["ph", ["菲律宾", "菲律賓", "马尼拉", "philippines", "ph", "🇵🇭"]],
  ["us", ["美国", "美國", "美西", "美东", "北美", "洛杉矶", "圣何塞", "硅谷", "西雅图", "纽约", "达拉斯", "芝加哥", "迈阿密", "凤凰城", "波特兰", "united states", "usa", "us", "lax", "sjc", "nyc", "dfw", "sea", "🇺🇸"]],
  ["ca", ["加拿大", "多伦多", "温哥华", "canada", "ca", "yyz", "🇨🇦"]],
  ["uk", ["英国", "英國", "伦敦", "london", "uk", "gb", "lhr", "🇬🇧"]],
  ["de", ["德国", "德國", "法兰克福", "柏林", "germany", "de", "fra", "🇩🇪"]],
  ["fr", ["法国", "法國", "巴黎", "france", "fr", "cdg", "🇫🇷"]],
  ["nl", ["荷兰", "荷蘭", "阿姆斯特丹", "netherlands", "nl", "ams", "🇳🇱"]],
  ["se", ["瑞典", "斯德哥尔摩", "sweden", "se", "🇸🇪"]],
  ["pl", ["波兰", "华沙", "poland", "pl", "🇵🇱"]],
  ["es", ["西班牙", "马德里", "spain", "es", "🇪🇸"]],
  ["it", ["意大利", "米兰", "italy", "it", "🇮🇹"]],
  ["ru", ["俄罗斯", "俄羅斯", "莫斯科", "圣彼得堡", "russia", "ru", "🇷🇺"]],
  ["tr", ["土耳其", "伊斯坦布尔", "turkey", "tr", "🇹🇷"]],
  ["au", ["澳大利亚", "澳洲", "悉尼", "墨尔本", "australia", "au", "🇦🇺"]],
  ["br", ["巴西", "圣保罗", "brazil", "br", "🇧🇷"]],
  ["ae", ["阿联酋", "迪拜", "dubai", "uae", "ae", "🇦🇪"]],
  ["in", ["印度", "孟买", "india", "in", "🇮🇳"]],
];

/** 拉丁字母缩写要按词边界匹配："rus" 里不能算 us，"flash" 里不能算 la。 */
const REGION_MATCHERS = NODE_REGION_WORDS.map(([code, words]) => {
  const parts = words.map((word) => (/^[a-z]+$/.test(word)
    ? "(?<![a-z])" + word + "(?![a-z])"
    : word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
  return { code, pattern: new RegExp(parts.join("|")) };
});

// "CN 中转 / CN-01" 是国内出口；"CN2 GIA / CN2 GT" 是回国优化线路的代号，
// 节点多落在洛杉矶/圣何塞，不能算国内。差别只在后面跟不跟数字。
REGION_MATCHERS.push({ code: "cn", pattern: /(?<![a-z])cn(?![a-z0-9])/ });

export const NODE_REGION_LABELS = {
  cn: "国内", hk: "香港", tw: "台湾", jp: "日本", kr: "韩国", sg: "新加坡",
  my: "马来西亚", th: "泰国", vn: "越南", id: "印尼", ph: "菲律宾",
  us: "美国", ca: "加拿大", uk: "英国", de: "德国", fr: "法国", nl: "荷兰",
  se: "瑞典", pl: "波兰", es: "西班牙", it: "意大利", ru: "俄罗斯",
  tr: "土耳其", au: "澳大利亚", br: "巴西", ae: "阿联酋", in: "印度",
};

/**
 * 节点 → 出口区域代码，判不出来返回 ""。
 * 取最后一个命中的区域：机场习惯把中转链路写成「入口 出口」（沪日 / 上海 → 洛杉矶），
 * 出口在后面，按最后一个命中判定才不会把「香港中转 日本」当成香港。
 */
export function nodeRegion(node) {
  const name = String(node?.name || "").trim().toLowerCase();
  if (!name) return "";
  let found = "";
  for (const rule of REGION_MATCHERS) {
    if (rule.pattern.test(name)) found = rule.code;
  }
  return found;
}

export function nodeRegionLabel(code) {
  return NODE_REGION_LABELS[code] || "";
}

/**
 * 区服 → 可接受的节点区域，按优先级排列。
 * 区服后面的条目是同语区的备选：没有韩服节点时用日本节点，比直接绕去美国近得多。
 */
export const NODE_REGION_PRESETS = {
  cn: ["cn"],
  hk: ["hk"],
  tw: ["tw", "hk"],
  jp: ["jp", "kr"],
  kr: ["kr", "jp"],
  sea: ["sg", "my", "th", "vn", "id", "ph", "hk"],
  asia: ["hk", "tw", "jp", "kr", "sg"],
  na: ["us", "ca"],
  eu: ["de", "uk", "fr", "nl", "se", "pl", "es", "it"],
  ru: ["ru"],
  au: ["au"],
  in: ["in"],
  br: ["br"],
  tr: ["tr"],
  ae: ["ae"],
  // auto：不限出口区域，等价于旧行为（全局测速选最快）。只有明确要「不按区服」才用它。
  auto: [],
};

export const REGION_TARGET_NAMES = Object.keys(NODE_REGION_PRESETS);

export function regionTargets(region) {
  const targets = NODE_REGION_PRESETS[String(region?.target || "")];
  return Array.isArray(targets) ? targets : [];
}

/**
 * 区服表：每款游戏的服务器分区。
 * - 国内网游只有国服（target=cn）：订阅里有国内中转节点才走节点，
 *   否则直连最快——把国服流量绕去香港是梯子行为，ping 反而更高。
 * - 国际游戏按玩家实际进的服分（亚服/美服/欧服），选错区服就是绕地球。
 * - 表里没有的游戏不显示区服选择，沿用原来的「自动测速选最快」。
 * domains 只写能确认的游戏自有域名（官网/登录/更新），不写第三方大域，
 * 否则规则会连带把不相干的流量塞进节点。
 */
export const GAME_SERVER_REGIONS = {
  genshin: [
    { id: "cn", name: "国服", target: "cn", domains: ["yuanshen.com", "mihoyo.com", "mihoyocdn.com"] },
    { id: "asia", name: "国际服 · 亚服", target: "asia", domains: ["hoyoverse.com", "hoyolab.com"] },
    { id: "na", name: "国际服 · 美服", target: "na", domains: ["hoyoverse.com", "hoyolab.com"] },
    { id: "eu", name: "国际服 · 欧服", target: "eu", domains: ["hoyoverse.com", "hoyolab.com"] },
  ],
  starrail: [
    { id: "cn", name: "国服", target: "cn", domains: ["mihoyo.com", "mihoyocdn.com"] },
    { id: "asia", name: "国际服 · 亚服", target: "asia", domains: ["hoyoverse.com", "hoyolab.com"] },
    { id: "na", name: "国际服 · 美服", target: "na", domains: ["hoyoverse.com", "hoyolab.com"] },
    { id: "eu", name: "国际服 · 欧服", target: "eu", domains: ["hoyoverse.com", "hoyolab.com"] },
  ],
  zzz: [
    { id: "cn", name: "国服", target: "cn", domains: ["mihoyo.com", "mihoyocdn.com"] },
    { id: "asia", name: "国际服 · 亚服", target: "asia", domains: ["hoyoverse.com", "hoyolab.com"] },
    { id: "na", name: "国际服 · 美服", target: "na", domains: ["hoyoverse.com", "hoyolab.com"] },
    { id: "eu", name: "国际服 · 欧服", target: "eu", domains: ["hoyoverse.com", "hoyolab.com"] },
  ],
  honkai3: [
    { id: "cn", name: "国服", target: "cn", domains: ["mihoyo.com", "mihoyocdn.com"] },
    { id: "asia", name: "国际服 · 亚服", target: "asia", domains: ["hoyoverse.com"] },
    { id: "na", name: "国际服 · 美服", target: "na", domains: ["hoyoverse.com"] },
    { id: "eu", name: "国际服 · 欧服", target: "eu", domains: ["hoyoverse.com"] },
  ],
  wuthering: [
    { id: "cn", name: "国服", target: "cn", domains: ["kurogame.com"] },
    { id: "asia", name: "国际服 · 亚服", target: "asia" },
    { id: "na", name: "国际服 · 美服", target: "na" },
    { id: "eu", name: "国际服 · 欧服", target: "eu" },
  ],
  snowbreak: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "国际服", target: "asia" },
  ],
  towerfantasy: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "国际服", target: "asia" },
  ],
  punishing: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "国际服", target: "asia" },
  ],
  lol: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "tw", name: "台服", target: "tw" },
    { id: "kr", name: "韩服", target: "kr" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  valorant: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  cs2: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  dota2: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "sea", name: "东南亚服", target: "sea" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  pubg: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "sea", name: "东南亚服", target: "sea" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  apex: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  // 超级动物大逃杀：游戏主菜单只有 NA / EU / SA / AS 四个分区，
  // 没有国服（国区玩家也连 AS），所以这里不设 target=cn 的条目——那会判成「无需加速」。
  superanimalroyale: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
    { id: "sa", name: "南美服", target: "br" },
  ],
  naraka: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "亚服", target: "asia" },
  ],
  overwatch: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  wow: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "tw", name: "亚服（台服）", target: "tw" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  ff14: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "jp", name: "日服", target: "jp" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  lostark: [
    { id: "kr", name: "韩服", target: "kr" },
    { id: "ru", name: "俄服", target: "ru" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  bdo: [
    { id: "tw", name: "台服", target: "tw" },
    { id: "kr", name: "韩服", target: "kr" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  warframe: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  hearthstone: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  sc2: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  d3: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  d4: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  wot: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "亚服", target: "asia" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  wows: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "亚服", target: "asia" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  warthunder: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  r6: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  bf2042: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  cod: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  halo: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  destiny2: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  eso: [
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  gw2: [
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  newworld: [
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  poe: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  poe2: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  rocketleague: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  eafc: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  pes: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  nba2k: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
  ],
  sf6: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  tekken8: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  tekken7: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  mk1: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  kof15: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  ggst: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  dbfz: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  marvel: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  finals: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  deadlock: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  squad: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  hll: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  hunt: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  tarkov: [
    { id: "ru", name: "俄服", target: "ru" },
    { id: "eu", name: "欧服", target: "eu" },
    { id: "asia", name: "亚服", target: "asia" },
  ],
  idv: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "国际服 · 亚服", target: "asia" },
    { id: "na", name: "国际服 · 美服", target: "na" },
    { id: "eu", name: "国际服 · 欧服", target: "eu" },
  ],
  maplestory: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "国际服", target: "asia" },
  ],
  // ── 手游（手机端游戏库的 id 也走这张表） ──────────────
  lolm: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  pubgm: [{ id: "cn", name: "国服", target: "cn" }],
  pubgm_global: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "sea", name: "东南亚服", target: "sea" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  codm: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "国际服 · 亚服", target: "asia" },
    { id: "na", name: "国际服 · 美服", target: "na" },
    { id: "eu", name: "国际服 · 欧服", target: "eu" },
  ],
  identityv: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "国际服 · 亚服", target: "asia" },
    { id: "na", name: "国际服 · 美服", target: "na" },
    { id: "eu", name: "国际服 · 欧服", target: "eu" },
  ],
  mlbb: [
    { id: "sea", name: "东南亚服", target: "sea" },
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  aov: [
    { id: "tw", name: "台服", target: "tw" },
    { id: "sea", name: "东南亚服", target: "sea" },
    { id: "asia", name: "亚服", target: "asia" },
  ],
  freefire: [
    { id: "sea", name: "东南亚服", target: "sea" },
    { id: "asia", name: "亚服", target: "asia" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  farlight: [
    { id: "asia", name: "亚服", target: "asia" },
    { id: "sea", name: "东南亚服", target: "sea" },
    { id: "na", name: "美服", target: "na" },
    { id: "eu", name: "欧服", target: "eu" },
  ],
  mahjong: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "jp", name: "日服", target: "jp" },
    { id: "asia", name: "国际服 · 亚服", target: "asia" },
  ],
  brawlstars: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "国际服 · 亚服", target: "asia" },
    { id: "na", name: "国际服 · 美服", target: "na" },
    { id: "eu", name: "国际服 · 欧服", target: "eu" },
  ],
  clashroyale: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "国际服 · 亚服", target: "asia" },
    { id: "na", name: "国际服 · 美服", target: "na" },
    { id: "eu", name: "国际服 · 欧服", target: "eu" },
  ],
  knivesout: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "jp", name: "日服", target: "jp" },
    { id: "asia", name: "亚服", target: "asia" },
  ],
  naraka_m: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "asia", name: "亚服", target: "asia" },
  ],
  aion: [
    { id: "cn", name: "国服", target: "cn" },
    { id: "tw", name: "台服", target: "tw" },
    { id: "kr", name: "韩服", target: "kr" },
  ],
  // 国内网游：只有国服。做成区服条目是为了让「加速=直连」这件事说出来，
  // 而不是把它们塞进香港节点（那是梯子的做法，国服 ping 只会更高）。
  crossfire: [{ id: "cn", name: "国服", target: "cn" }],
  cfm: [{ id: "cn", name: "国服", target: "cn" }],
  dnf: [{ id: "cn", name: "国服", target: "cn" }],
  dnfm: [{ id: "cn", name: "国服", target: "cn" }],
  nz: [{ id: "cn", name: "国服", target: "cn" }],
  qq3guo: [{ id: "cn", name: "国服", target: "cn" }],
  qqspeed: [{ id: "cn", name: "国服", target: "cn" }],
  qqspeedm: [{ id: "cn", name: "国服", target: "cn" }],
  kartrider: [{ id: "cn", name: "国服", target: "cn" }],
  mhxy: [{ id: "cn", name: "国服", target: "cn" }],
  xyq3: [{ id: "cn", name: "国服", target: "cn" }],
  wenda: [{ id: "cn", name: "国服", target: "cn" }],
  longzhigu: [{ id: "cn", name: "国服", target: "cn" }],
  jx3: [{ id: "cn", name: "国服", target: "cn" }],
  tianya: [{ id: "cn", name: "国服", target: "cn" }],
  nishuihan: [{ id: "cn", name: "国服", target: "cn" }],
  yanyun: [{ id: "cn", name: "国服", target: "cn" }],
  taikoo: [{ id: "cn", name: "国服", target: "cn" }],
  deltaforce: [{ id: "cn", name: "国服", target: "cn" }],
  delta_m: [{ id: "cn", name: "国服", target: "cn" }],
  honorofkings: [{ id: "cn", name: "国服", target: "cn" }],
  jkchess: [{ id: "cn", name: "国服", target: "cn" }],
  eggy: [{ id: "cn", name: "国服", target: "cn" }],
  yuanmeng: [{ id: "cn", name: "国服", target: "cn" }],
  onmyoji: [{ id: "cn", name: "国服", target: "cn" }],
  arknights: [{ id: "cn", name: "国服", target: "cn" }],
  azurlane: [{ id: "cn", name: "国服", target: "cn" }],
  alchemy: [{ id: "cn", name: "国服", target: "cn" }],
  nikke: [{ id: "cn", name: "国服", target: "cn" }],
  mrfz: [{ id: "cn", name: "国服", target: "cn" }],
  arknights_pc: [{ id: "cn", name: "国服", target: "cn" }],
};

const REGION_NAME_MAX = 24;

function cleanText(value, max) {
  return String(value ?? "").trim().slice(0, max);
}

function cleanDomains(list) {
  const out = [];
  for (const item of Array.isArray(list) ? list : []) {
    const domain = cleanText(item, 120).toLowerCase().replace(/^\.+/, "");
    if (!domain) continue;
    if (!/^[a-z0-9][a-z0-9.-]*\.[a-z]{2,}$/.test(domain)) continue;
    if (!out.includes(domain)) out.push(domain);
  }
  return out;
}

/** 区服条目归一化：不明来源的数据（清单/接口）也只会得到合法结构。 */
export function normalizeRegion(region) {
  if (!region || typeof region !== "object") return null;
  const id = cleanText(region.id, 32);
  if (!id) return null;
  const target = REGION_TARGET_NAMES.includes(String(region.target)) ? String(region.target) : "auto";
  return {
    id,
    name: cleanText(region.name, REGION_NAME_MAX) || id,
    target,
    domains: cleanDomains(region.domains),
  };
}

/**
 * 一款游戏可选的区服。
 * 优先用区服表；清单里自带 regions 的（以后由 build-catalog 生成）也能用；
 * 都没有就返回空数组——界面不显示区服选择，沿用原来的自动选路。
 */
export function gameRegionsFor(gameId, game = null) {
  const curated = GAME_SERVER_REGIONS[String(gameId || "")];
  const source = Array.isArray(curated) && curated.length
    ? curated
    : (game && Array.isArray(game.regions) ? game.regions : []);
  return source.map(normalizeRegion).filter(Boolean);
}

/** 记住的区服失效（换游戏/数据更新）时回退到默认区服（列表第一项）。 */
export function pickRegion(regions, savedId) {
  const list = Array.isArray(regions) ? regions : [];
  if (!list.length) return null;
  const wanted = list.find((region) => region.id === savedId);
  return wanted || list[0];
}

/**
 * 装的是不是国际客户端。二游同一款游戏的国服与国际服 exe 名往往完全一样
 * （绝区零两边都是 ZenlessZoneZero.exe），能区分的只有安装路径：
 * 国服走「miHoYo Launcher / 米哈游启动器」，国际服走 HoYoPlay，注册表图标也带 _global。
 */
export function isGlobalInstallPath(pathText) {
  const text = String(pathText || "").replace(/\//g, "\\").toLowerCase();
  if (!text) return false;
  if (text.includes("mihoyo launcher") || text.includes("米哈游")) return false;
  return /hoyoplay|hoyoverse|oversea|_global/.test(text);
}

/** 国际服区服：id 是 asia/na/eu，或者名字里写明「国际服」。 */
export function isIntlRegion(region) {
  const id = String(region?.id || "");
  return id === "asia" || id === "na" || id === "eu" || /国际服/.test(String(region?.name || ""));
}

/**
 * 没存过区服时该默认选哪个。
 * 国际客户端默认「国际服」——默认落在国服会判定成直连（订阅里没有国内节点），
 * 用户看到的就是「无需加速」，国际服反而一次都没被选上。国服客户端仍取列表第一项。
 */
export function defaultRegionId(regions, { globalInstall = false } = {}) {
  const list = Array.isArray(regions) ? regions : [];
  if (!list.length) return "";
  if (globalInstall) {
    const intl = list.find((region) => isIntlRegion(region));
    if (intl) return intl.id;
  }
  return list[0].id || "";
}

/** 区服匹配的节点：按预设优先级排（香港 → 台湾 → 日本 → 韩国 → 新加坡），同级保持订阅顺序。 */
export function regionCandidates(region, nodes) {
  const targets = regionTargets(region);
  if (!targets.length) return [];
  const ranked = [];
  for (const node of Array.isArray(nodes) ? nodes : []) {
    const code = nodeRegion(node);
    const rank = targets.indexOf(code);
    if (rank === -1) continue;
    ranked.push({ node, rank });
  }
  ranked.sort((left, right) => left.rank - right.rank);
  return ranked.map((item) => item.node);
}

/**
 * 区服方案（纯函数，界面和后端共用同一套判定）：
 * - node：区内有节点，只用这些节点；
 * - fallback：订阅里没有这个区服的节点，只能用现有节点（界面要提示"不是本区节点"）；
 * - direct：国内区服又没有国内节点——直连最快，不该为了"看起来在加速"把国服流量绕出国。
 */
export function regionPlan(region, nodes) {
  const candidates = region ? regionCandidates(region, nodes) : [];
  if (!region) return { mode: "auto", candidates: [], targets: [] };
  const targets = regionTargets(region);
  if (candidates.length) return { mode: "node", candidates: candidates.map((node) => node.name), targets };
  return { mode: targets.includes("cn") ? "direct" : "fallback", candidates: [], targets };
}

/** 节点是否属于当前区服；没有区服约束时一律算匹配。 */
export function nodeInRegion(node, region) {
  const targets = regionTargets(region);
  if (!targets.length) return true;
  const code = typeof node?.region === "string" ? node.region : nodeRegion(node);
  return targets.includes(code);
}

export function regionLabel(region) {
  if (!region) return "";
  const code = typeof region === "string" ? region : region.target;
  const names = { cn: "国内", asia: "亚洲", sea: "东南亚", na: "北美", eu: "欧洲", ru: "俄罗斯", auto: "自动" };
  return names[code] || (region.name ? String(region.name) : "");
}

/**
 * 手机端要用的同一份数据：scripts/sync-shared.mjs 把它写成 assets/www/regions.json，
 * Kotlin 的 ServerRegions 直接读，不必在 Kotlin 里再抄一遍关键词和区服表（抄了就一定漂移）。
 * rules 用正则源码传递：Kotlin 的 Regex 与这里的写法兼容（都用 (?<!..)/(?!..) 前瞻后顾）。
 */
export const SERVER_REGION_DATA = {
  version: 1,
  labels: NODE_REGION_LABELS,
  rules: REGION_MATCHERS.map((rule) => ({ code: rule.code, pattern: rule.pattern.source })),
  presets: NODE_REGION_PRESETS,
  games: Object.fromEntries(Object.entries(GAME_SERVER_REGIONS).map(([gameId, list]) => [
    gameId,
    list
      .map((region) => normalizeRegion(region))
      .filter(Boolean)
      .map((region) => ({ id: region.id, name: region.name, target: region.target })),
  ])),
};
