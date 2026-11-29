import fs from "node:fs";
import YAML from "yaml";
import { buildMihomoConfig } from "../src/config.js";
const nodes = JSON.parse(fs.readFileSync("data/nodes.json", "utf8")).nodes;
const profile = { id: "cs2", name: "CS2", processes: ["cs2.exe"], domains: [] };
const config = buildMihomoConfig({ nodes, mode: "tun", settings: { profile, secret: "game-test" } });
fs.writeFileSync("data/config-game.yaml", YAML.stringify(config, { lineWidth: 0 }));
console.log("rules=" + config.rules.length + " last=" + config.rules.at(-1));
