//! 区服表数据：由 shared/server-regions.js 一次性生成，之后以本文件为准。
//! 手改这里没问题，但别再回头改 JS 那份——两份数据一定会漂移。

use super::regions::RegionWord;

pub(crate) static REGION_WORDS: &[(&str, &[RegionWord])] = &[
    (
        "cn",
        &[
            RegionWord::Literal("中国"),
            RegionWord::Literal("国内"),
            RegionWord::Literal("回国"),
            RegionWord::Literal("上海"),
            RegionWord::Literal("北京"),
            RegionWord::Literal("广州"),
            RegionWord::Literal("深圳"),
            RegionWord::Literal("杭州"),
            RegionWord::Literal("南京"),
            RegionWord::Literal("苏州"),
            RegionWord::Literal("成都"),
            RegionWord::Literal("重庆"),
            RegionWord::Literal("武汉"),
            RegionWord::Literal("长沙"),
            RegionWord::Literal("青岛"),
            RegionWord::Literal("天津"),
            RegionWord::Literal("厦门"),
            RegionWord::Literal("福州"),
            RegionWord::Literal("合肥"),
            RegionWord::Literal("郑州"),
            RegionWord::Literal("西安"),
            RegionWord::Literal("沈阳"),
            RegionWord::Literal("大连"),
            RegionWord::Literal("济南"),
            RegionWord::Literal("南宁"),
            RegionWord::Literal("昆明"),
            RegionWord::Literal("宁波"),
            RegionWord::Literal("无锡"),
            RegionWord::Literal("江苏"),
            RegionWord::Literal("浙江"),
            RegionWord::Literal("广东"),
        ],
    ),
    (
        "hk",
        &[
            RegionWord::Literal("香港"),
            RegionWord::Literal("深港"),
            RegionWord::Literal("沪港"),
            RegionWord::Literal("京港"),
            RegionWord::Literal("穗港"),
            RegionWord::Literal("广港"),
            RegionWord::Literal("港"),
            RegionWord::Literal("hong kong"),
            RegionWord::AsciiWord("hongkong"),
            RegionWord::AsciiWord("hk"),
            RegionWord::AsciiWord("hkg"),
            RegionWord::Literal("🇭🇰"),
        ],
    ),
    (
        "tw",
        &[
            RegionWord::Literal("台湾"),
            RegionWord::Literal("台灣"),
            RegionWord::Literal("台北"),
            RegionWord::Literal("新北"),
            RegionWord::Literal("台服"),
            RegionWord::AsciiWord("taiwan"),
            RegionWord::AsciiWord("tw"),
            RegionWord::AsciiWord("tpe"),
            RegionWord::Literal("🇹🇼"),
        ],
    ),
    (
        "jp",
        &[
            RegionWord::Literal("日本"),
            RegionWord::Literal("东京"),
            RegionWord::Literal("大阪"),
            RegionWord::Literal("名古屋"),
            RegionWord::Literal("埼玉"),
            RegionWord::Literal("茨城"),
            RegionWord::Literal("沪日"),
            RegionWord::Literal("日服"),
            RegionWord::AsciiWord("japan"),
            RegionWord::AsciiWord("tokyo"),
            RegionWord::AsciiWord("osaka"),
            RegionWord::AsciiWord("jp"),
            RegionWord::AsciiWord("nrt"),
            RegionWord::Literal("🇯🇵"),
        ],
    ),
    (
        "kr",
        &[
            RegionWord::Literal("韩国"),
            RegionWord::Literal("韓國"),
            RegionWord::Literal("首尔"),
            RegionWord::Literal("仁川"),
            RegionWord::Literal("韩服"),
            RegionWord::Literal("韩"),
            RegionWord::AsciiWord("korea"),
            RegionWord::AsciiWord("seoul"),
            RegionWord::AsciiWord("kr"),
            RegionWord::AsciiWord("icn"),
            RegionWord::Literal("🇰🇷"),
        ],
    ),
    (
        "sg",
        &[
            RegionWord::Literal("新加坡"),
            RegionWord::Literal("狮城"),
            RegionWord::Literal("獅城"),
            RegionWord::AsciiWord("singapore"),
            RegionWord::AsciiWord("sg"),
            RegionWord::AsciiWord("sgp"),
            RegionWord::Literal("🇸🇬"),
        ],
    ),
    (
        "my",
        &[
            RegionWord::Literal("马来西亚"),
            RegionWord::Literal("馬來西亞"),
            RegionWord::Literal("吉隆坡"),
            RegionWord::AsciiWord("malaysia"),
            RegionWord::AsciiWord("my"),
            RegionWord::Literal("🇲🇾"),
        ],
    ),
    (
        "th",
        &[
            RegionWord::Literal("泰国"),
            RegionWord::Literal("泰國"),
            RegionWord::Literal("曼谷"),
            RegionWord::AsciiWord("thailand"),
            RegionWord::AsciiWord("th"),
            RegionWord::Literal("🇹🇭"),
        ],
    ),
    (
        "vn",
        &[
            RegionWord::Literal("越南"),
            RegionWord::Literal("河内"),
            RegionWord::Literal("胡志明"),
            RegionWord::AsciiWord("vietnam"),
            RegionWord::AsciiWord("vn"),
            RegionWord::Literal("🇻🇳"),
        ],
    ),
    (
        "id",
        &[
            RegionWord::Literal("印尼"),
            RegionWord::Literal("印度尼西亚"),
            RegionWord::Literal("雅加达"),
            RegionWord::AsciiWord("indonesia"),
            RegionWord::AsciiWord("id"),
            RegionWord::Literal("🇮🇩"),
        ],
    ),
    (
        "ph",
        &[
            RegionWord::Literal("菲律宾"),
            RegionWord::Literal("菲律賓"),
            RegionWord::Literal("马尼拉"),
            RegionWord::AsciiWord("philippines"),
            RegionWord::AsciiWord("ph"),
            RegionWord::Literal("🇵🇭"),
        ],
    ),
    (
        "us",
        &[
            RegionWord::Literal("美国"),
            RegionWord::Literal("美國"),
            RegionWord::Literal("美西"),
            RegionWord::Literal("美东"),
            RegionWord::Literal("北美"),
            RegionWord::Literal("洛杉矶"),
            RegionWord::Literal("圣何塞"),
            RegionWord::Literal("硅谷"),
            RegionWord::Literal("西雅图"),
            RegionWord::Literal("纽约"),
            RegionWord::Literal("达拉斯"),
            RegionWord::Literal("芝加哥"),
            RegionWord::Literal("迈阿密"),
            RegionWord::Literal("凤凰城"),
            RegionWord::Literal("波特兰"),
            RegionWord::Literal("united states"),
            RegionWord::AsciiWord("usa"),
            RegionWord::AsciiWord("us"),
            RegionWord::AsciiWord("lax"),
            RegionWord::AsciiWord("sjc"),
            RegionWord::AsciiWord("nyc"),
            RegionWord::AsciiWord("dfw"),
            RegionWord::AsciiWord("sea"),
            RegionWord::Literal("🇺🇸"),
        ],
    ),
    (
        "ca",
        &[
            RegionWord::Literal("加拿大"),
            RegionWord::Literal("多伦多"),
            RegionWord::Literal("温哥华"),
            RegionWord::AsciiWord("canada"),
            RegionWord::AsciiWord("ca"),
            RegionWord::AsciiWord("yyz"),
            RegionWord::Literal("🇨🇦"),
        ],
    ),
    (
        "uk",
        &[
            RegionWord::Literal("英国"),
            RegionWord::Literal("英國"),
            RegionWord::Literal("伦敦"),
            RegionWord::AsciiWord("london"),
            RegionWord::AsciiWord("uk"),
            RegionWord::AsciiWord("gb"),
            RegionWord::AsciiWord("lhr"),
            RegionWord::Literal("🇬🇧"),
        ],
    ),
    (
        "de",
        &[
            RegionWord::Literal("德国"),
            RegionWord::Literal("德國"),
            RegionWord::Literal("法兰克福"),
            RegionWord::Literal("柏林"),
            RegionWord::AsciiWord("germany"),
            RegionWord::AsciiWord("de"),
            RegionWord::AsciiWord("fra"),
            RegionWord::Literal("🇩🇪"),
        ],
    ),
    (
        "fr",
        &[
            RegionWord::Literal("法国"),
            RegionWord::Literal("法國"),
            RegionWord::Literal("巴黎"),
            RegionWord::AsciiWord("france"),
            RegionWord::AsciiWord("fr"),
            RegionWord::AsciiWord("cdg"),
            RegionWord::Literal("🇫🇷"),
        ],
    ),
    (
        "nl",
        &[
            RegionWord::Literal("荷兰"),
            RegionWord::Literal("荷蘭"),
            RegionWord::Literal("阿姆斯特丹"),
            RegionWord::AsciiWord("netherlands"),
            RegionWord::AsciiWord("nl"),
            RegionWord::AsciiWord("ams"),
            RegionWord::Literal("🇳🇱"),
        ],
    ),
    (
        "se",
        &[
            RegionWord::Literal("瑞典"),
            RegionWord::Literal("斯德哥尔摩"),
            RegionWord::AsciiWord("sweden"),
            RegionWord::AsciiWord("se"),
            RegionWord::Literal("🇸🇪"),
        ],
    ),
    (
        "pl",
        &[
            RegionWord::Literal("波兰"),
            RegionWord::Literal("华沙"),
            RegionWord::AsciiWord("poland"),
            RegionWord::AsciiWord("pl"),
            RegionWord::Literal("🇵🇱"),
        ],
    ),
    (
        "es",
        &[
            RegionWord::Literal("西班牙"),
            RegionWord::Literal("马德里"),
            RegionWord::AsciiWord("spain"),
            RegionWord::AsciiWord("es"),
            RegionWord::Literal("🇪🇸"),
        ],
    ),
    (
        "it",
        &[
            RegionWord::Literal("意大利"),
            RegionWord::Literal("米兰"),
            RegionWord::AsciiWord("italy"),
            RegionWord::AsciiWord("it"),
            RegionWord::Literal("🇮🇹"),
        ],
    ),
    (
        "ru",
        &[
            RegionWord::Literal("俄罗斯"),
            RegionWord::Literal("俄羅斯"),
            RegionWord::Literal("莫斯科"),
            RegionWord::Literal("圣彼得堡"),
            RegionWord::AsciiWord("russia"),
            RegionWord::AsciiWord("ru"),
            RegionWord::Literal("🇷🇺"),
        ],
    ),
    (
        "tr",
        &[
            RegionWord::Literal("土耳其"),
            RegionWord::Literal("伊斯坦布尔"),
            RegionWord::AsciiWord("turkey"),
            RegionWord::AsciiWord("tr"),
            RegionWord::Literal("🇹🇷"),
        ],
    ),
    (
        "au",
        &[
            RegionWord::Literal("澳大利亚"),
            RegionWord::Literal("澳洲"),
            RegionWord::Literal("悉尼"),
            RegionWord::Literal("墨尔本"),
            RegionWord::AsciiWord("australia"),
            RegionWord::AsciiWord("au"),
            RegionWord::Literal("🇦🇺"),
        ],
    ),
    (
        "br",
        &[
            RegionWord::Literal("巴西"),
            RegionWord::Literal("圣保罗"),
            RegionWord::AsciiWord("brazil"),
            RegionWord::AsciiWord("br"),
            RegionWord::Literal("🇧🇷"),
        ],
    ),
    (
        "ae",
        &[
            RegionWord::Literal("阿联酋"),
            RegionWord::Literal("迪拜"),
            RegionWord::AsciiWord("dubai"),
            RegionWord::AsciiWord("uae"),
            RegionWord::AsciiWord("ae"),
            RegionWord::Literal("🇦🇪"),
        ],
    ),
    (
        "in",
        &[
            RegionWord::Literal("印度"),
            RegionWord::Literal("孟买"),
            RegionWord::AsciiWord("india"),
            RegionWord::AsciiWord("in"),
            RegionWord::Literal("🇮🇳"),
        ],
    ),
    ("cn", &[RegionWord::AsciiWordNoDigit("cn")]),
];

pub(crate) static REGION_LABELS: &[(&str, &str)] = &[
    ("cn", "国内"),
    ("hk", "香港"),
    ("tw", "台湾"),
    ("jp", "日本"),
    ("kr", "韩国"),
    ("sg", "新加坡"),
    ("my", "马来西亚"),
    ("th", "泰国"),
    ("vn", "越南"),
    ("id", "印尼"),
    ("ph", "菲律宾"),
    ("us", "美国"),
    ("ca", "加拿大"),
    ("uk", "英国"),
    ("de", "德国"),
    ("fr", "法国"),
    ("nl", "荷兰"),
    ("se", "瑞典"),
    ("pl", "波兰"),
    ("es", "西班牙"),
    ("it", "意大利"),
    ("ru", "俄罗斯"),
    ("tr", "土耳其"),
    ("au", "澳大利亚"),
    ("br", "巴西"),
    ("ae", "阿联酋"),
    ("in", "印度"),
];

pub(crate) static REGION_PRESETS: &[(&str, &[&str])] = &[
    ("cn", &["cn"]),
    ("hk", &["hk"]),
    ("tw", &["tw", "hk"]),
    ("jp", &["jp", "kr"]),
    ("kr", &["kr", "jp"]),
    ("sea", &["sg", "my", "th", "vn", "id", "ph", "hk"]),
    ("asia", &["hk", "tw", "jp", "kr", "sg"]),
    ("na", &["us", "ca"]),
    ("eu", &["de", "uk", "fr", "nl", "se", "pl", "es", "it"]),
    ("ru", &["ru"]),
    ("au", &["au"]),
    ("in", &["in"]),
    ("br", &["br"]),
    ("tr", &["tr"]),
    ("ae", &["ae"]),
    ("auto", &[]),
];

pub(crate) struct RawRegion {
    pub id: &'static str,
    pub name: &'static str,
    pub target: &'static str,
    pub domains: &'static [&'static str],
}

pub(crate) static GAME_REGIONS: &[(&str, &[RawRegion])] = &[
    (
        "genshin",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &["yuanshen.com", "mihoyo.com", "mihoyocdn.com"],
            },
            RawRegion {
                id: "asia",
                name: "国际服 · 亚服",
                target: "asia",
                domains: &["hoyoverse.com", "hoyolab.com"],
            },
            RawRegion {
                id: "na",
                name: "国际服 · 美服",
                target: "na",
                domains: &["hoyoverse.com", "hoyolab.com"],
            },
            RawRegion {
                id: "eu",
                name: "国际服 · 欧服",
                target: "eu",
                domains: &["hoyoverse.com", "hoyolab.com"],
            },
        ],
    ),
    (
        "starrail",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &["mihoyo.com", "mihoyocdn.com"],
            },
            RawRegion {
                id: "asia",
                name: "国际服 · 亚服",
                target: "asia",
                domains: &["hoyoverse.com", "hoyolab.com"],
            },
            RawRegion {
                id: "na",
                name: "国际服 · 美服",
                target: "na",
                domains: &["hoyoverse.com", "hoyolab.com"],
            },
            RawRegion {
                id: "eu",
                name: "国际服 · 欧服",
                target: "eu",
                domains: &["hoyoverse.com", "hoyolab.com"],
            },
        ],
    ),
    (
        "zzz",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &["mihoyo.com", "mihoyocdn.com"],
            },
            RawRegion {
                id: "asia",
                name: "国际服 · 亚服",
                target: "asia",
                domains: &["hoyoverse.com", "hoyolab.com"],
            },
            RawRegion {
                id: "na",
                name: "国际服 · 美服",
                target: "na",
                domains: &["hoyoverse.com", "hoyolab.com"],
            },
            RawRegion {
                id: "eu",
                name: "国际服 · 欧服",
                target: "eu",
                domains: &["hoyoverse.com", "hoyolab.com"],
            },
        ],
    ),
    (
        "honkai3",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &["mihoyo.com", "mihoyocdn.com"],
            },
            RawRegion {
                id: "asia",
                name: "国际服 · 亚服",
                target: "asia",
                domains: &["hoyoverse.com"],
            },
            RawRegion {
                id: "na",
                name: "国际服 · 美服",
                target: "na",
                domains: &["hoyoverse.com"],
            },
            RawRegion {
                id: "eu",
                name: "国际服 · 欧服",
                target: "eu",
                domains: &["hoyoverse.com"],
            },
        ],
    ),
    (
        "wuthering",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &["kurogame.com"],
            },
            RawRegion {
                id: "asia",
                name: "国际服 · 亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "国际服 · 美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "国际服 · 欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "snowbreak",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "国际服",
                target: "asia",
                domains: &[],
            },
        ],
    ),
    (
        "towerfantasy",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "国际服",
                target: "asia",
                domains: &[],
            },
        ],
    ),
    (
        "punishing",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "国际服",
                target: "asia",
                domains: &[],
            },
        ],
    ),
    (
        "lol",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "tw",
                name: "台服",
                target: "tw",
                domains: &[],
            },
            RawRegion {
                id: "kr",
                name: "韩服",
                target: "kr",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "valorant",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "cs2",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "dota2",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "sea",
                name: "东南亚服",
                target: "sea",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "pubg",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "sea",
                name: "东南亚服",
                target: "sea",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "apex",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    // 超级动物大逃杀：游戏主菜单只有 NA / EU / SA / AS 四个分区，没有国服
    // （国区玩家也连 AS），所以不设 target=cn 的条目——那会判成「无需加速」。
    (
        "superanimalroyale",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
            RawRegion {
                id: "sa",
                name: "南美服",
                target: "br",
                domains: &[],
            },
        ],
    ),
    (
        "naraka",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
        ],
    ),
    (
        "overwatch",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "wow",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "tw",
                name: "亚服（台服）",
                target: "tw",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "ff14",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "jp",
                name: "日服",
                target: "jp",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "lostark",
        &[
            RawRegion {
                id: "kr",
                name: "韩服",
                target: "kr",
                domains: &[],
            },
            RawRegion {
                id: "ru",
                name: "俄服",
                target: "ru",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "bdo",
        &[
            RawRegion {
                id: "tw",
                name: "台服",
                target: "tw",
                domains: &[],
            },
            RawRegion {
                id: "kr",
                name: "韩服",
                target: "kr",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "warframe",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "hearthstone",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "sc2",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "d3",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "d4",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "wot",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "wows",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "warthunder",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "r6",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "bf2042",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "cod",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "halo",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "destiny2",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "eso",
        &[
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "gw2",
        &[
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "newworld",
        &[
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "poe",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "poe2",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "rocketleague",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "eafc",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "pes",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "nba2k",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
        ],
    ),
    (
        "sf6",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "tekken8",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "tekken7",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "mk1",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "kof15",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "ggst",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "dbfz",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "marvel",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "finals",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "deadlock",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "squad",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "hll",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "hunt",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "tarkov",
        &[
            RawRegion {
                id: "ru",
                name: "俄服",
                target: "ru",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
        ],
    ),
    (
        "idv",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "国际服 · 亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "国际服 · 美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "国际服 · 欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "maplestory",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "国际服",
                target: "asia",
                domains: &[],
            },
        ],
    ),
    (
        "lolm",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "pubgm",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "pubgm_global",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "sea",
                name: "东南亚服",
                target: "sea",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "codm",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "国际服 · 亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "国际服 · 美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "国际服 · 欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "identityv",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "国际服 · 亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "国际服 · 美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "国际服 · 欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "mlbb",
        &[
            RawRegion {
                id: "sea",
                name: "东南亚服",
                target: "sea",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "aov",
        &[
            RawRegion {
                id: "tw",
                name: "台服",
                target: "tw",
                domains: &[],
            },
            RawRegion {
                id: "sea",
                name: "东南亚服",
                target: "sea",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
        ],
    ),
    (
        "freefire",
        &[
            RawRegion {
                id: "sea",
                name: "东南亚服",
                target: "sea",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "farlight",
        &[
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "sea",
                name: "东南亚服",
                target: "sea",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "mahjong",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "jp",
                name: "日服",
                target: "jp",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "国际服 · 亚服",
                target: "asia",
                domains: &[],
            },
        ],
    ),
    (
        "brawlstars",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "国际服 · 亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "国际服 · 美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "国际服 · 欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "clashroyale",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "国际服 · 亚服",
                target: "asia",
                domains: &[],
            },
            RawRegion {
                id: "na",
                name: "国际服 · 美服",
                target: "na",
                domains: &[],
            },
            RawRegion {
                id: "eu",
                name: "国际服 · 欧服",
                target: "eu",
                domains: &[],
            },
        ],
    ),
    (
        "knivesout",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "jp",
                name: "日服",
                target: "jp",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
        ],
    ),
    (
        "naraka_m",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "asia",
                name: "亚服",
                target: "asia",
                domains: &[],
            },
        ],
    ),
    (
        "aion",
        &[
            RawRegion {
                id: "cn",
                name: "国服",
                target: "cn",
                domains: &[],
            },
            RawRegion {
                id: "tw",
                name: "台服",
                target: "tw",
                domains: &[],
            },
            RawRegion {
                id: "kr",
                name: "韩服",
                target: "kr",
                domains: &[],
            },
        ],
    ),
    (
        "crossfire",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "cfm",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "dnf",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "dnfm",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "nz",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "qq3guo",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "qqspeed",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "qqspeedm",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "kartrider",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "mhxy",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "xyq3",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "wenda",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "longzhigu",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "jx3",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "tianya",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "nishuihan",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "yanyun",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "taikoo",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "deltaforce",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "delta_m",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "honorofkings",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "jkchess",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "eggy",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "yuanmeng",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "onmyoji",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "arknights",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "azurlane",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "alchemy",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "nikke",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "mrfz",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
    (
        "arknights_pc",
        &[RawRegion {
            id: "cn",
            name: "国服",
            target: "cn",
            domains: &[],
        }],
    ),
];
