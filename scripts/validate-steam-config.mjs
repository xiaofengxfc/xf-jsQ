import fs from "node:fs";
import YAML from "yaml";
import { buildMihomoConfig } from "../src/config.js";
const nodes = JSON.parse(fs.readFileSync("data/nodes.json", "utf8")).nodes;
const config = buildMihomoConfig({
  nodes,
  mode: "tun",
  settings: { profile: "steam", secret: "steam-test", gameProcesses: ["steam.exe", "steamwebhelper.exe", "steamservice.exe"] },
});
fs.writeFileSync("data/config-steam.yaml", YAML.stringify(config, { lineWidth: 0 }));
console.log("rules=" + config.rules.length + " last=" + config.rules.at(-1));
