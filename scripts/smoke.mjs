import { AcceleratorApp } from "../src/app.js";

const app = new AcceleratorApp();
const url = process.argv[2];
try {
  const sub = await app.importSubscription(url);
  console.log("IMPORT", JSON.stringify({ count: sub.count, format: sub.format, errors: sub.errors.length }));
  const results = await app.testNodes(null, { samples: 2 });
  console.log("RESULTS");
  for (const item of results) {
    console.log([item.name, item.type, "avg=" + item.avg, "min=" + item.min, "jitter=" + item.jitter, "loss=" + item.loss, "entry=" + item.entryMs].join(" | "));
  }
  console.log("STATUS", JSON.stringify(app.status().core));
} catch (error) {
  console.error("FAILED:", error.stack || error.message);
  console.log("CORE_LOGS:");
  for (const line of app.core.logs.slice(-25)) console.log(line.level, line.line);
  process.exitCode = 1;
} finally {
  await app.shutdown();
}
