import test from "node:test";
import assert from "node:assert/strict";
import {
  classifyMedia, classifyAdapter, parseAdapterList, pickAdapter, pickFromInterfaces, NetworkMonitor,
  networkFingerprint, isTunnelInterface, isTunnelAddress,
} from "../src/network.js";

test("网卡介质 → 网络类型", () => {
  assert.equal(classifyMedia("Native 802.11"), "wifi");
  assert.equal(classifyMedia("802.3"), "ethernet");
  assert.equal(classifyMedia("BlueTooth"), "bluetooth", "蓝牙 PAN 的 MediaType 也是 802.3，要先判蓝牙");
  assert.equal(classifyMedia("Wireless WAN"), "cellular");
  assert.equal(classifyMedia("Unspecified"), "");
  assert.equal(classifyMedia(""), "");
  // PhysicalMediaType 是 Unspecified 时才看 MediaType。
  assert.equal(classifyAdapter({ media: "Unspecified", mediaType: "802.3" }), "ethernet");
  assert.equal(classifyAdapter({ media: "Native 802.11", mediaType: "Native 802.11" }), "wifi");
  assert.equal(classifyAdapter({ media: "Unspecified", mediaType: "Unspecified" }), "");
  assert.equal(classifyAdapter(null), "");
});

test("PowerShell 输出解析：数组、单对象、坏数据", () => {
  const list = parseAdapterList('[{"desc":"a","status":"Up"}]');
  assert.equal(list.length, 1);
  assert.equal(parseAdapterList('{"desc":"a","status":"Up"}').length, 1);
  assert.deepEqual(parseAdapterList(""), []);
  assert.deepEqual(parseAdapterList("not json"), []);
  assert.deepEqual(parseAdapterList("\uFEFF[{\"desc\":\"b\"}]").length, 1);
});

test("挑当前在用的物理网卡：排除 TUN/TAP，按默认路由度量排序", () => {
  const adapters = [
    // 开着 TUN 时系统里会有这张低度量的虚拟网卡，不能让它冒充「有线网络」。
    { desc: "Mihomo TUN", media: "Unspecified", mediaType: "Unspecified", metric: 1, status: "Up" },
    { desc: "TAP-Windows Adapter V9", media: "802.3", mediaType: "802.3", metric: 2, status: "Up" },
    { desc: "Realtek PCIe GbE Family Controller", media: "802.3", mediaType: "802.3", metric: 25, status: "Up" },
    { desc: "Realtek RTL8852BE WiFi 6 802.11ax PCIe Adapter", media: "Native 802.11", mediaType: "Native 802.11", metric: 40, status: "Up" },
    { desc: "Bluetooth Device (Personal Area Network)", media: "BlueTooth", mediaType: "802.3", metric: 99999, status: "Disconnected" },
  ];
  const picked = pickAdapter(adapters);
  assert.equal(picked.type, "ethernet");
  assert.match(picked.desc, /Realtek PCIe/);
});

test("只有无线网卡在线时识别成 Wi-Fi；没有可用网卡返回 null", () => {
  const picked = pickAdapter([
    { desc: "Intel(R) Wi-Fi 6 AX201 160MHz", media: "Native 802.11", mediaType: "Native 802.11", metric: 35, status: "Up" },
  ]);
  assert.equal(picked.type, "wifi");
  assert.equal(pickAdapter([]), null);
  assert.equal(pickAdapter([{ desc: "Hyper-V Virtual Ethernet Adapter", media: "802.3", status: "Up" }]), null);
});

test("PowerShell 不可用时按网卡名兜底", () => {
  const interfaces = {
    "Loopback Pseudo-Interface 1": [{ family: "IPv4", internal: true, address: "127.0.0.1" }],
    "以太网": [{ family: "IPv4", internal: false, address: "192.168.1.10" }],
    "WLAN": [{ family: "IPv4", internal: false, address: "192.168.1.11" }],
  };
  assert.equal(pickFromInterfaces(interfaces).type, "wifi");
  assert.equal(pickFromInterfaces({ "以太网": interfaces["以太网"] }).type, "ethernet");
  assert.equal(pickFromInterfaces({}), null);
});

test("网络监视器只读缓存，识别失败不覆盖上一次结果", async () => {
  let calls = 0;
  const monitor = new NetworkMonitor({
    detect: async () => {
      calls += 1;
      if (calls === 2) throw new Error("powershell 挂了");
      return { type: "ethernet" };
    },
  });
  assert.equal(monitor.current(), null, "还没识别完时不能瞎猜");
  await monitor.refresh();
  assert.deepEqual(monitor.current(), { type: "ethernet" });
  await monitor.refresh();
  assert.deepEqual(monitor.current(), { type: "ethernet" }, "失败时保留上一次识别的结果");
  assert.equal(calls, 2);
});

test("隧道网卡的名字与地址被认出来，真实网卡不会被误判", () => {
  for (const name of ["Meta", "Meta 2", "mihomo", "utun3", "tun0", "wireguard", "OpenVPN TAP"]) {
    assert.equal(isTunnelInterface(name), true, name + " 应该算隧道网卡");
  }
  for (const name of ["以太网", "WLAN", "Ethernet 2", "Wi-Fi", "Loopback Pseudo-Interface 1"]) {
    assert.equal(isTunnelInterface(name), false, name + " 是真实网卡");
  }
  assert.equal(isTunnelAddress("198.18.0.1"), true);
  assert.equal(isTunnelAddress("198.19.4.2"), true);
  assert.equal(isTunnelAddress("169.254.10.20"), true);
  assert.equal(isTunnelAddress("192.168.1.10"), false);
  assert.equal(isTunnelAddress("10.0.0.5"), false);
});

test("刚连上加速（TUN 网卡上线）不算换网：指纹只认真实网的 IPv4", () => {
  const physical = { type: "ethernet", adapter: "Realtek PCIe GbE" };
  const before = {
    "以太网": [{ family: "IPv4", internal: false, address: "192.168.1.10" }],
    "Loopback Pseudo-Interface 1": [{ family: "IPv4", internal: true, address: "127.0.0.1" }],
  };
  const after = {
    ...before,
    // mihomo 建 TUN 后多出来的网卡：名字叫 Meta，地址落在 fake-ip 段。
    "Meta": [{ family: "IPv4", internal: false, address: "198.18.0.1" }],
    "以太网 2": [{ family: "IPv4", internal: false, address: "169.254.33.7" }],
  };
  assert.equal(networkFingerprint(physical, before), networkFingerprint(physical, after));
  // 真换网（同一块网卡换了 IPv4）必须还能识别出来。
  const moved = { "以太网": [{ family: "IPv4", internal: false, address: "192.168.2.10" }] };
  assert.notEqual(networkFingerprint(physical, before), networkFingerprint(physical, moved));
});
