// 手机互传页面的行为（无界面浏览器 + 假的宿主接口，见 src/test/page.mjs）：node --test 'plugins/phone-transfer/test/*.test.mjs'
// 真 Windows 上的（手机真的连上、收发、通知）要在真机上测

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, test } from "node:test";
import vm from "node:vm";
import { closeBrowser, openPage, skip } from "../../../src/test/page.mjs";

after(closeBrowser);

const done = async (page) => assert.deepEqual(await page.close(), [], "页面里不该有 JS 错误");

// 地址、备用地址、密钥、保存路径各不相同，复制错了一眼能看出来
const ON = {
  enabled: true, running: true, error: null, name: "OFFICE-PC", host: "office-pc.local", ip: "10.0.0.8",
  port: 40001, key: "Ab3dE6gH", saveDir: "D:\\收到的文件", apk: true,
};
const open = async (phoneStatus = ON, config = {}) => {
  const page = await openPage("plugins/phone-transfer", { phoneStatus, ...config });
  await page.enter({ code: "open" });
  await page.waitFor("document.getElementById('ps-name')", "页面画好了");
  return page;
};
const lastCopy = async (page) => (await page.calls("copyText")).at(-1)?.args;
// 页面画的二维码对不对：在 Node 里用同一个库按预期网址独立生成一份，逐格比对（页面每个黑格是一段 "Mx,y…"，坐标含 4 格白边）
const qrlib = vm.createContext({});
vm.runInContext(`${readFileSync(new URL("../qrcodegen.js", import.meta.url), "utf8")};this.lib = qrcodegen;`, qrlib);
const modulesOf = (text) => {
  const qr = qrlib.lib.QrCode.encodeText(text, qrlib.lib.QrCode.Ecc.MEDIUM);
  const out = [];
  for (let y = 0; y < qr.size; y++) for (let x = 0; x < qr.size; x++) if (qr.getModule(x, y)) out.push(`${x + 4},${y + 4}`);
  return out.sort();
};
const shownModules = async (page, id) =>
  (await page.eval(`document.querySelector(${JSON.stringify(`#${id} path`)}).getAttribute("d")`)).match(/M\d+,\d+/g).map((m) => m.slice(1)).sort();
const ZH_LINK = "https://www.icloud.com/shortcuts/fdf46f6926ee480b87f4a33e0bb7f9cf";
const EN_LINK = "https://www.icloud.com/shortcuts/76e44c68f80e4aef902cc783522e7f37";
const noDots = async (page) => assert.ok(!(await page.eval("document.body.innerText")).includes("·"), "不用「·」分隔");
const hidden = (page, id) => page.eval(`document.getElementById(${JSON.stringify(id)}).hidden`);

test("已开启：设备名、状态、四行连接信息和两个入口；说明收进「地址」「密钥」后的图标，页面上不占行", { skip }, async () => {
  const page = await open();
  assert.equal(await page.text("#ps-name"), "OFFICE-PC");
  assert.equal(await page.text("#ps-status"), "运行中");
  assert.ok(await page.eval("!!document.getElementById('ps-addr-tip') && !!document.getElementById('ps-key-tip')"));
  assert.equal(await page.eval("document.querySelector('#ps-main .hint')"), null, "主视图里没有整行的提示");
  assert.equal(await page.eval("document.getElementById('ps-tip')"), null, "没悬停时不显示提示卡片");
  await noDots(page);
  assert.equal(await page.eval("document.getElementById('ps-status').className"), "on");
  assert.equal(await page.text("#ps-addr"), "office-pc.local:40001");
  assert.equal(await page.text("#ps-ip"), "10.0.0.8:40001");
  assert.equal(await page.text("#ps-key"), "Ab3dE6gH");
  assert.equal(await page.text("#ps-dir"), "D:\\收到的文件");
  assert.ok(await page.eval("!!document.getElementById('ps-ios') && !!document.getElementById('ps-android')"));
  await done(page);
});

test("说明图标：鼠标移上去、Tab 到上面各弹出自己的提示；移开、Esc 收起", { skip }, async () => {
  const page = await open();
  const WIFI = "手机和电脑需连接同一个 Wi-Fi";
  const SECURITY = "密钥以明文传输。同一网络中的其他设备截获密钥后，可读写这台电脑的剪贴板，并向这台电脑上传任意文件。建议仅在专用网络中使用。";
  await page.eval("document.getElementById('ps-addr-tip').dispatchEvent(new MouseEvent('mouseenter'))");
  await page.waitFor("document.getElementById('ps-tip')", "悬停后弹出提示");
  assert.equal(await page.text("#ps-tip"), WIFI);
  await page.eval("document.getElementById('ps-addr-tip').dispatchEvent(new MouseEvent('mouseleave'))");
  assert.equal(await page.eval("document.getElementById('ps-tip')"), null, "移开就收起");
  await page.eval("document.getElementById('ps-key-tip').focus()");
  assert.equal(await page.text("#ps-tip"), SECURITY);
  await page.key("Escape");
  assert.equal(await page.eval("document.getElementById('ps-tip')"), null, "Esc 收起");
  await done(page);
});

test("每个复制按钮写进剪贴板的是自己那一行的值", { skip }, async () => {
  const page = await open();
  await page.click("#ps-addr-copy");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'copyText')", "调了 copyText");
  assert.equal(await lastCopy(page), "office-pc.local:40001");
  assert.equal(await page.text("#ps-addr-copy"), "已复制");
  await page.click("#ps-ip-copy");
  await page.waitFor("window.__testHost.calls.filter((c) => c.method === 'copyText').length === 2");
  assert.equal(await lastCopy(page), "10.0.0.8:40001");
  await page.click("#ps-key-copy");
  await page.waitFor("window.__testHost.calls.filter((c) => c.method === 'copyText').length === 3");
  assert.equal(await lastCopy(page), "Ab3dE6gH");
  assert.equal((await page.calls("copyText")).length, 3);
  await done(page);
});

test("点复制变成「已复制」时，这一列按钮的宽度都不变", { skip }, async () => {
  const page = await open();
  const widths = () => page.eval("['ps-addr-copy', 'ps-ip-copy', 'ps-key-copy', 'ps-dir-open'].map((id) => document.getElementById(id).offsetWidth)");
  const before = await widths();
  await page.click("#ps-addr-copy");
  await page.waitFor("document.getElementById('ps-addr-copy').textContent === '已复制'", "按钮变成已复制");
  assert.deepEqual(await widths(), before);
  await done(page);
});

test("「打开」用系统方式打开保存文件夹", { skip }, async () => {
  const page = await open();
  await page.click("#ps-dir-open");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'openPath')");
  assert.deepEqual(await page.calls("openPath"), [{ method: "openPath", args: "D:\\收到的文件" }]);
  await done(page);
});

test("未启用：只提示去设置里开，不显示地址、密钥和入口", { skip }, async () => {
  const page = await open({ ...ON, enabled: false, running: false, key: "", ip: null });
  assert.equal(await page.text("#ps-status"), "未启用");
  assert.match(await page.text("#ps-hint"), /设置 → 插件/);
  await noDots(page);
  assert.equal(await page.eval("document.getElementById('ps-status').className"), "");
  assert.equal(await page.eval("document.getElementById('ps-rows')"), null);
  assert.equal(await page.eval("document.getElementById('ps-ios')"), null);
  assert.equal(await page.eval("document.getElementById('ps-key-tip')"), null, "没开着不显示明文提示");
  await done(page);
});

test("刚保存的设置还在生效中（pending）：隔一会儿再取，生效后显示新端口并停止再取", { skip }, async () => {
  const page = await open({ ...ON, pending: true });
  assert.equal(await page.text("#ps-addr"), "office-pc.local:40001");
  await page.waitFor("window.__testHost.calls.filter((c) => c.method === 'phoneStatus').length >= 2", "生效中会再取");
  await page.eval(`window.__testConfig.phoneStatus = ${JSON.stringify({ ...ON, port: 40002, pending: false })}`);
  await page.waitFor("document.getElementById('ps-addr').textContent === 'office-pc.local:40002'", "生效后显示新端口");
  const calls = (await page.calls("phoneStatus")).length;
  await new Promise((r) => setTimeout(r, 900));
  assert.equal((await page.calls("phoneStatus")).length, calls, "生效了就不再取");
  await done(page);
});

test("没在生效中：进入页面只取一次状态", { skip }, async () => {
  const page = await open();
  await new Promise((r) => setTimeout(r, 900));
  assert.equal((await page.calls("phoneStatus")).length, 1);
  await done(page);
});

test("出错：状态行显示错误原因（红色），连接信息照常显示", { skip }, async () => {
  const page = await open({ ...ON, running: false, error: "端口 40001 已被其他程序占用，请在设置中更换端口" });
  assert.match(await page.text("#ps-status"), /端口 40001 已被其他程序占用/);
  assert.equal(await page.eval("document.getElementById('ps-status').className"), "err");
  assert.doesNotMatch(await page.text("#ps-status"), /运行中/);
  assert.equal(await page.text("#ps-addr"), "office-pc.local:40001");
  await done(page);
});

test("没有网络（ip 为 null）：备用地址显示「未连接网络」，没有复制按钮", { skip }, async () => {
  const page = await open({ ...ON, ip: null });
  assert.equal(await page.text("#ps-ip"), "未连接网络");
  assert.equal(await page.eval("document.getElementById('ps-ip-copy')"), null);
  await page.click("#ps-android");
  assert.equal(await page.text("#ps-apk-url"), "未连接网络");
  assert.equal(await page.eval("document.getElementById('ps-apk-copy')"), null);
  assert.equal(await page.eval("document.getElementById('ps-apk-qr')"), null, "没有地址就不画二维码");
  await done(page);
});

test("设置 iOS 快捷指令：扫码和链接都是中文版快捷指令，地址和密钥是实际值，可复制，能返回", { skip }, async () => {
  const page = await open();
  await page.click("#ps-ios");
  assert.equal(await hidden(page, "ps-main"), true);
  assert.equal(await hidden(page, "ps-head"), false);
  assert.equal(await page.text("#ps-title"), "设置 iOS 快捷指令");
  assert.ok((await page.eval("[...document.querySelectorAll('#ps-sub .act')].map((e) => e.textContent)")).includes("添加到主屏幕"));
  assert.ok(!(await page.text("#ps-sub")).includes("iPad"), "不再提 iPad 自动同步");
  assert.notDeepEqual(modulesOf(ZH_LINK), modulesOf(EN_LINK), "两个链接的码不一样，下面的比对才分得出");
  assert.deepEqual(await shownModules(page, "ps-ios-qr"), modulesOf(ZH_LINK));
  assert.equal(await page.text("#ps-ios-url"), ZH_LINK);
  assert.equal(await page.text("#ps-ios-addr"), "office-pc.local:40001");
  assert.equal(await page.text("#ps-ios-key"), "Ab3dE6gH");
  assert.ok((await page.eval("[...document.querySelectorAll('#ps-sub .act')].map((e) => e.textContent)")).includes("允许共享大量数据"));
  await noDots(page);
  await page.click("#ps-ios-copy");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'copyText')");
  assert.equal(await lastCopy(page), ZH_LINK);
  await page.click("#ps-ios-addr-copy");
  await page.waitFor("window.__testHost.calls.filter((c) => c.method === 'copyText').length === 2");
  assert.equal(await lastCopy(page), "office-pc.local:40001");
  await page.click("#ps-ios-key-copy");
  await page.waitFor("window.__testHost.calls.filter((c) => c.method === 'copyText').length === 3");
  assert.equal(await lastCopy(page), "Ab3dE6gH");
  await page.click("#ps-back");
  assert.equal(await hidden(page, "ps-main"), false);
  assert.equal(await hidden(page, "ps-sub"), true);
  assert.equal(await page.text("#ps-name"), "OFFICE-PC");
  await done(page);
});

test("步骤视图里按 Esc 先返回（拦下，不交给宿主）；主视图里的 Esc 不拦，交给宿主关面板", { skip }, async () => {
  const page = await open();
  // 记下每次 Esc 到宿主的 SDK 监听时有没有被页面拦下（SDK 也是 setTimeout 后看 defaultPrevented）
  await page.eval("window.__esc = []; addEventListener('keydown', (e) => e.key === 'Escape' && setTimeout(() => window.__esc.push(e.defaultPrevented)))");
  await page.key("Escape");
  await page.waitFor("window.__esc.length === 1");
  assert.deepEqual(await page.eval("window.__esc"), [false]);
  await page.click("#ps-android");
  assert.equal(await hidden(page, "ps-main"), true);
  await page.key("Escape");
  await page.waitFor("window.__esc.length === 2");
  assert.deepEqual(await page.eval("window.__esc"), [false, true]);
  assert.equal(await hidden(page, "ps-main"), false);
  await done(page);
});

test("安装 Android App：二维码和链接都是下载地址（ip:端口/app），复制的是它；返回回到主视图", { skip }, async () => {
  const page = await open();
  await page.click("#ps-android");
  assert.equal(await hidden(page, "ps-main"), true);
  assert.equal(await page.text("#ps-title"), "安装 Android App");
  assert.equal(await page.text("#ps-apk-url"), "http://10.0.0.8:40001/app");
  // 干扰：只差端口的地址
  assert.notDeepEqual(modulesOf("http://10.0.0.8:40001/app"), modulesOf("http://10.0.0.8:40002/app"));
  assert.deepEqual(await shownModules(page, "ps-apk-qr"), modulesOf("http://10.0.0.8:40001/app"));
  assert.equal(await page.text("#ps-android-key"), "Ab3dE6gH");
  await noDots(page);
  await page.click("#ps-apk-copy");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'copyText')");
  assert.equal(await lastCopy(page), "http://10.0.0.8:40001/app");
  await page.click("#ps-back");
  assert.equal(await hidden(page, "ps-main"), false);
  await done(page);
});

test("安装包没带安卓 App（apk 为 false）：只提示，没有地址", { skip }, async () => {
  const page = await open({ ...ON, apk: false });
  await page.click("#ps-android");
  assert.equal(await page.text("#ps-apk-none"), "本安装包未附带 Android App");
  assert.equal(await page.eval("document.getElementById('ps-apk-url')"), null);
  await done(page);
});

test("再次进入（从设置窗口回来）重新取状态：开启后显示出来", { skip }, async () => {
  const page = await open({ ...ON, enabled: false, running: false });
  assert.match(await page.text("#ps-status"), /未启用/);
  await page.eval("window.__testConfig.phoneStatus = { ...window.__testConfig.phoneStatus, enabled: true, running: true, key: 'NewKey123' }");
  await page.enter({ code: "open" });
  await page.waitFor("document.getElementById('ps-key')?.textContent === 'NewKey123'", "新状态显示出来");
  assert.equal((await page.calls("phoneStatus")).length, 2);
  await done(page);
});

test("英文界面：文案、英文版快捷指令的码和链接", { skip }, async () => {
  const page = await open(ON, { lang: "en" });
  assert.equal(await page.text("#ps-status"), "Running");
  assert.equal(await page.text("#ps-ip-copy"), "Copy");
  await page.eval("document.getElementById('ps-key-tip').focus()");
  assert.match(await page.text("#ps-tip"), /^The key is sent in plain text\..*Use only on private networks\.$/);
  await page.click("#ps-ios");
  assert.equal(await page.text("#ps-title"), "Set up iOS shortcut");
  assert.ok((await page.eval("[...document.querySelectorAll('#ps-sub .act')].map((e) => e.textContent)")).includes("Add to Home Screen"));
  assert.deepEqual(await shownModules(page, "ps-ios-qr"), modulesOf(EN_LINK));
  assert.equal(await page.text("#ps-ios-url"), EN_LINK);
  assert.ok((await page.eval("[...document.querySelectorAll('#ps-sub .act')].map((e) => e.textContent)")).includes("Allow Sharing Large Amounts of Data"));
  assert.equal(await page.text("#ps-ios-addr"), "office-pc.local:40001");
  assert.equal(await page.text("#ps-back"), "Back");
  await done(page);
});
