import fs from "node:fs";
import { buildMihomoConfig } from "../src/config.js";
import YAML from "yaml";

const cache = JSON.parse(fs.readFileSync("data/nodes.json", "utf8"));
const nodes = cache.nodes;
for (const mode of ["system", "tun"]) {
  const config = buildMihomoConfig({ nodes, mode, settings: { secret: "test-secret", gameProcesses: ["GenshinImpact.exe"] } });
  const file = "data/config-" + mode + ".yaml";
  fs.writeFileSync(file, YAML.stringify(config, { lineWidth: 0 }));
  const parsed = YAML.parse(fs.readFileSync(file, "utf8"));
  console.log(mode, "yaml_ok", parsed.proxies.length, "nodes", "tun=" + parsed.tun.enable, "rules=" + parsed.rules.length);
}
