// 备忘录存取（lib/store.js）：哪种情况都不丢、不盖、不误删。假的宿主接口和编辑器，node --test 'plugins/memo/test/*.test.mjs'

import assert from "node:assert/strict";
import { test } from "node:test";
import { createStore } from "../lib/store.js";

const DAY = 86_400_000;
const NOW = Date.UTC(2026, 11, 1);

// files：{ 名字: 文字，null = 太大读不出 }。fail 里写了的接口就报错；wait 里写了的先等它（Promise）
function host(files = {}, data = {}) {
  const disk = new Map(Object.entries(files).map(([n, text], i) => [n, { text, modified: NOW + i }]));
  const db = new Map(Object.entries(data));
  const fail = {};
  const wait = {};
  const calls = [];
  // Windows 的文件名不分大小写
  const key = (n) => [...disk.keys()].find((k) => k.toLowerCase() === n.toLowerCase());
  const need = (n) => key(n) ?? assert.fail(`「${n}」不存在`);
  const api = (method, fn) => async (...args) => {
    calls.push([method, ...args]);
    await wait[method];
    const why = typeof fail[method] === "function" ? fail[method](...args) : fail[method];
    if (why) throw new Error(why);
    return fn(...args);
  };
  return {
    disk, db, fail, wait, calls,
    // 不带最近删除、图片
    texts: () => Object.fromEntries([...disk].filter(([n]) => !n.includes("/")).map(([n, f]) => [n, f.text])),
    called: (method) => calls.filter(([m]) => m === method).map(([, ...args]) => args),
    helper: {
      files: {
        list: api("list", ({ dir = "", withText } = {}) => {
          const prefix = dir && `${dir}/`;
          return [...disk]
            .filter(([n]) => n.startsWith(prefix) && !n.slice(prefix.length).includes("/"))
            .map(([n, f]) => ({ name: n.slice(prefix.length), modified: f.modified, ...(withText ? { text: f.text } : {}) }));
        }),
        read: api("read", (n) => disk.get(need(n)).text ?? assert.fail(`「${n}」不是 UTF-8 编码`)),
        write: api("write", (n, text, o = {}) => {
          if (o.create && key(n)) return false;
          disk.delete(key(n));
          disk.set(n, { text, modified: NOW + DAY });
          return true;
        }),
        rename: api("rename", (a, b) => {
          if (key(b) && a.toLowerCase() !== b.toLowerCase()) throw new Error(`「${b}」已存在`);
          const f = disk.get(need(a));
          disk.delete(key(a));
          disk.set(b, f);
        }),
        remove: api("remove", (n) => void disk.delete(need(n))),
      },
      db: {
        get: api("get", (k) => structuredClone(db.get(k) ?? null)),
        set: api("set", (k, v) => void db.set(k, structuredClone(v))),
        remove: api("dbRemove", (k) => void db.delete(k)),
      },
    },
  };
}

function editor() {
  let text = "";
  let cursor = 0;
  return {
    text: () => text,
    load(t, at = Infinity) {
      text = t;
      cursor = Math.min(at, t.length);
    },
    insertText(t, pos = cursor) {
      text = text.slice(0, pos) + t + text.slice(pos);
      cursor = pos + t.length;
    },
    cursor: () => cursor,
    scrollTop: () => 0,
  };
}

// 打开页面；load: false = 先不载入
async function open(h, { load = true } = {}) {
  const ed = editor();
  const errors = [];
  const store = createStore({ ...h.helper, ed, now: () => NOW + DAY, onError: (e) => errors.push(e?.message ?? null) });
  if (load) await store.load();
  return { store, ed, errors, error: () => errors.at(-1) ?? null };
}
const LAST = (name) => ({ last: { name, cursor: 0, scroll: 0 } });
const byName = (store, name) => store.notes.find((n) => n.name === name);

test("\\r\\n 的文件：打开、换条、关掉都不改写它；改过才写", async () => {
  const crlf = "# 外来\r\n正文\r\n";
  const h = host({ "外来.md": crlf, "甲.md": "甲" }, LAST("外来.md"));
  const { store, ed } = await open(h);
  assert.equal(ed.text(), "# 外来\n正文\n");
  await store.leave();
  store.show(byName(store, "甲.md"));
  await store.leave();
  store.show(byName(store, "外来.md"));
  await store.close();
  assert.deepEqual(h.texts(), { "外来.md": crlf, "甲.md": "甲" });
  assert.deepEqual([...h.called("write"), ...h.called("rename"), ...h.called("remove")], []);
  // 只有真的改了才写，写成 \n
  ed.insertText("加一行", ed.text().length);
  await store.close();
  assert.equal(h.texts()["外来.md"], "# 外来\n正文\n加一行");
});

test("编辑器放不进去时，正在编辑的还是原来那条，不会把它的内容写进另一条", async () => {
  const h = host({ "甲.md": "甲", "乙.md": "乙" }, LAST("甲.md"));
  const { store, ed } = await open(h);
  const load = ed.load;
  ed.load = () => assert.fail("放不进去");
  assert.throws(() => store.show(byName(store, "乙.md")));
  ed.load = load;
  ed.insertText("改", 1);
  await store.close();
  assert.deepEqual(h.texts(), { "甲改.md": "甲改", "乙.md": "乙" });
});

test("存不成：flush、leave 说没成，编辑器里的还在；好了以后能存下", async () => {
  const h = host({ "乙.md": "乙" });
  const { store, ed, error } = await open(h);
  ed.insertText("\n新写的");
  h.fail.write = "磁盘已满";
  assert.equal(await store.flush(), false);
  assert.equal(await store.leave(), false);
  assert.equal(error(), "磁盘已满");
  assert.equal(ed.text(), "乙\n新写的");
  assert.equal(h.texts()["乙.md"], "乙");
  delete h.fail.write;
  assert.equal(await store.leave(), true);
  assert.equal(error(), null, "存成了红字收起");
  assert.deepEqual(h.texts(), { "乙.md": "乙\n新写的" });
  assert.equal(h.db.has("unsaved"), false);
});

test("改名成功、写入失败：马上记下新名字，再存时只有一份文件", async () => {
  const h = host({ "旧.md": "旧" });
  const { store, ed } = await open(h);
  ed.load("新标题");
  h.fail.write = "磁盘已满";
  assert.equal(await store.flush(), false);
  assert.deepEqual(h.texts(), { "新标题.md": "旧" });
  assert.equal(store.cur.name, "新标题.md");
  assert.deepEqual(store.notes.map((n) => n.name), ["新标题.md"]);
  delete h.fail.write;
  await store.flush();
  assert.deepEqual(h.texts(), { "新标题.md": "新标题" });
});

test("存的时候又打了字：离开前再存一次", async () => {
  const h = host({ "甲.md": "甲" });
  const { store, ed } = await open(h);
  ed.insertText("\n一");
  let go;
  h.wait.write = new Promise((ok) => (go = ok));
  const left = store.leave();
  await new Promise((ok) => setTimeout(ok));
  ed.insertText("二");
  go();
  assert.equal(await left, true);
  assert.equal(h.texts()["甲.md"], "甲\n一二");
});

test("起名避开读不出内容的文件、窗口开着时新冒出来的文件，不分大小写", async () => {
  const h = host({ "Log.md": null });
  const { store, ed } = await open(h);
  ed.load("log");
  await store.leave();
  assert.deepEqual(h.texts(), { "Log.md": null, "log 2.md": "log" });
  // 载入以后别的程序放进来的
  h.disk.set("日志.md", { text: "别人写的", modified: NOW });
  h.disk.set("日志 2.md", { text: "也是别人写的", modified: NOW });
  store.showBlank();
  ed.load("日志");
  await store.leave();
  assert.equal(h.texts()["日志.md"], "别人写的");
  assert.equal(h.texts()["日志 2.md"], "也是别人写的");
  assert.equal(h.texts()["日志 3.md"], "日志");
  // 反例：没有重名就不加编号
  store.showBlank();
  ed.load("日志本");
  await store.leave();
  assert.equal(h.texts()["日志本.md"], "日志本");
});

test("一直说已存在：试几次就报错，内容还在编辑器里", async () => {
  const h = host();
  h.helper.files.write = async (...args) => (h.calls.push(["write", ...args]), false);
  const { store, ed, error } = await open(h);
  ed.load("日志");
  assert.equal(await store.leave(), false);
  assert.match(error(), /已存在/);
  assert.ok(h.called("write").length <= 20);
  assert.equal(ed.text(), "日志");
});

test("记到备忘录：不等载入就先写进硬盘；载入后打开它", async () => {
  const h = host({ "旧.md": "旧" });
  const { store, ed } = await open(h, { load: false });
  const e = await store.capture("要记下的\r\n第二行");
  assert.deepEqual(h.texts(), { "旧.md": "旧", "要记下的.md": "要记下的\n第二行" });
  await store.load();
  await store.openCaptured(e);
  assert.equal(ed.text(), "要记下的\n第二行");
  assert.equal(store.notes.length, 2, "列表里不重复");
  // 名字被占了（这时还不知道文件夹里有什么）：不盖
  const again = await open(h, { load: false });
  await again.store.capture("旧");
  assert.equal(h.texts()["旧.md"], "旧");
  assert.equal(h.texts()["旧 2.md"], "旧");
});

test("记到备忘录：正在编辑的存不成也照样记下，不换条", async () => {
  const h = host({ "甲.md": "甲" });
  const { store, ed } = await open(h);
  ed.insertText("\n没存成的");
  h.fail.write = (name) => name === "甲.md" && "文件被占用";
  const e = await store.capture("记一下");
  await store.openCaptured(e);
  assert.equal(h.texts()["记一下.md"], "记一下");
  assert.equal(ed.text(), "甲\n没存成的");
  assert.equal(store.cur.name, "甲.md");
});

test("记到备忘录也写不成：放进 helper.db，下次载入时存下", async () => {
  const h = host({ "甲.md": "甲" });
  h.fail.write = "磁盘已满";
  const first = await open(h, { load: false });
  const e = await first.store.capture("记一下");
  await first.store.load();
  await first.store.openCaptured(e);
  assert.equal(first.ed.text(), "记一下", "放在编辑器里，看得见");
  assert.equal(first.error(), "磁盘已满");
  await first.store.close();
  assert.deepEqual(h.db.get("unsaved").map((x) => x.text), ["记一下"]);
  delete h.fail.write;
  const next = await open(h);
  assert.deepEqual(h.texts(), { "甲.md": "甲", "记一下.md": "记一下" });
  assert.equal(next.ed.text(), "记一下");
  assert.equal(h.db.has("unsaved"), false, "存成后清掉");
});

test("还没载入就又有存不成的：不盖掉 helper.db 里以前留的", async () => {
  const h = host({}, { unsaved: [{ name: null, saved: "", text: "上次的" }] });
  h.fail.write = "磁盘已满";
  const { store } = await open(h, { load: false });
  await store.capture("这次的");
  assert.deepEqual(h.db.get("unsaved").map((x) => x.text).sort(), ["上次的", "这次的"]);
  delete h.fail.write;
  await open(h);
  assert.deepEqual(h.texts(), { "上次的.md": "上次的", "这次的.md": "这次的" });
});

test("helper.db 读不出来：备忘录照样列出，以前留的不盖掉", async () => {
  const unsaved = [{ name: null, saved: "", text: "上次的" }];
  const h = host({ "甲.md": "甲" }, { unsaved });
  h.fail.get = "读不了";
  const { store, ed } = await open(h);
  assert.equal(ed.text(), "甲");
  ed.insertText("改", 1);
  h.fail.write = "磁盘已满";
  assert.equal(await store.close(), false);
  assert.deepEqual(h.db.get("unsaved"), unsaved);
});

test("关掉时存不成：下次载入接着写回原来那条", async () => {
  const h = host({ "甲.md": "甲\r\n", "乙.md": "乙" }, LAST("甲.md"));
  const first = await open(h);
  first.ed.insertText("新写的", 2);
  h.fail.write = "文件被占用";
  assert.equal(await first.store.close(), false);
  // 反例：还是写不成就接着留着，并放在编辑器里
  const second = await open(h);
  assert.equal(second.ed.text(), "甲\n新写的");
  assert.equal(second.error(), "文件被占用");
  assert.equal(h.db.get("unsaved").length, 1);
  delete h.fail.write;
  const third = await open(h);
  assert.deepEqual(h.texts(), { "甲.md": "甲\n新写的", "乙.md": "乙" });
  assert.equal(third.ed.text(), "甲\n新写的");
  assert.equal(h.db.has("unsaved"), false);
  // 反例：清掉以后再打开不会再存一遍
  await open(h);
  assert.equal(Object.keys(h.texts()).length, 2);
});

test("关掉时一次写入迟迟没有结果（页面先没了）：内容已经在 helper.db 里", async () => {
  const h = host({ "甲.md": "甲" });
  const { store, ed } = await open(h);
  ed.insertText("\n新写的");
  h.wait.write = new Promise(() => {});
  store.close();
  await new Promise((ok) => setTimeout(ok));
  assert.deepEqual(h.db.get("unsaved"), [{ name: "甲.md", saved: "甲", text: "甲\n新写的" }]);
  // 那次写入后来其实成了：下次只清掉，不多出一条
  h.disk.get("甲.md").text = "甲\n新写的";
  delete h.wait.write;
  await open(h);
  assert.deepEqual(h.texts(), { "甲.md": "甲\n新写的" });
  assert.equal(h.db.has("unsaved"), false);
});

test("没存成的那条被别处改过、没了、写不进去：另存成一条新的，不盖别处的", async () => {
  const unsaved = [{ name: "甲.md", saved: "甲", text: "甲\n我写的" }];
  for (const [files, fail, want] of [
    [{ "甲.md": "甲\n别处写的" }, null, { "甲.md": "甲\n别处写的", "甲 2.md": "甲\n我写的" }],
    [{}, null, { "甲.md": "甲\n我写的" }],
    [{ "甲.md": "甲" }, "甲.md", { "甲.md": "甲", "甲 2.md": "甲\n我写的" }],
    // 反例：没被改过，写回去
    [{ "甲.md": "甲" }, null, { "甲.md": "甲\n我写的" }],
  ]) {
    const h = host(files, { unsaved });
    h.fail.write = (name) => name === fail && "只读";
    const { ed } = await open(h);
    assert.deepEqual(h.texts(), want);
    assert.equal(ed.text(), "甲\n我写的", "打开的是它");
    assert.equal(h.db.has("unsaved"), false);
  }
});

test("载入期间已经在写了：不换条，写的不丢", async () => {
  const h = host({ "甲.md": "甲" });
  const { store, ed } = await open(h, { load: false });
  const loading = store.load();
  ed.insertText("等不及先写的");
  await loading;
  assert.equal(ed.text(), "等不及先写的");
  await store.leave();
  assert.deepEqual(h.texts(), { "甲.md": "甲", "等不及先写的.md": "等不及先写的" });
});

test("删空的那条离开时删掉；本来就空的、别处改过的、读不了的都不删", async () => {
  const h = host({ "甲.md": "甲" });
  const a = await open(h);
  a.ed.load("");
  await a.store.leave();
  assert.deepEqual(h.texts(), {});
  assert.deepEqual(a.store.notes, []);

  for (const [before, after, fail] of [["", "", null], ["甲", "甲\n别处写的", null], ["甲", "甲", "read"]]) {
    const k = host({ "甲.md": before });
    const { store, ed } = await open(k);
    ed.load("");
    k.disk.get("甲.md").text = after;
    if (fail) k.fail[fail] = "文件被占用";
    assert.equal(await store.leave(), true);
    assert.deepEqual(k.texts(), { "甲.md": after });
  }
});

test("删除、恢复：名字被看不见的文件占了就另起一个", async () => {
  const h = host({ "甲.md": "甲\r\n正文" });
  const { store } = await open(h);
  const entry = await store.toTrash(store.notes[0]);
  assert.deepEqual(h.texts(), {});
  store.showBlank();
  h.disk.set("甲.md", { text: "别人写的", modified: NOW });
  const note = await store.restore(entry);
  assert.equal(note.name, "甲 2.md");
  assert.deepEqual(h.texts(), { "甲.md": "别人写的", "甲 2.md": "甲\r\n正文" }, "恢复不改内容");
  assert.equal(note.text, "甲\n正文");
  assert.deepEqual(store.trash, []);
});

test("永久删除时清图片：别的备忘录不管用什么写法提到的都留着", async () => {
  const trashed = "A\n![](assets/x.png) ![](assets/mine.png)";
  const files = (other) => ({ [`.trash/${NOW}-a.md`]: trashed, "b.md": other, "assets/x.png": "", "assets/mine.png": "" });
  const purge = async (h) => {
    const { store } = await open(h);
    await store.purge([...store.trash]);
    await new Promise((ok) => setTimeout(ok));
    return [...h.disk.keys()].filter((n) => n.startsWith("assets/"));
  };
  for (const used of ["![a\\]b](assets/x.png)", "![][1]\n\n[1]: assets/x.png", '<img alt="x" src="assets/X.PNG">', "![](<assets/x.png> \"题\")", "![](assets/%78.png)"]) {
    assert.deepEqual(await purge(host(files(used))), ["assets/x.png"], used);
  }
  assert.deepEqual(await purge(host(files("没用图片"))), [], "反例：没人用就删");
  // 有一条读不出内容：都不删
  assert.equal((await purge(host({ ...files("没用图片"), "大.md": null }))).length, 2);
  // 载入以后别的窗口写进来的也算
  const h = host(files("没用图片"));
  const { store } = await open(h);
  h.disk.set("c.md", { text: "![](assets/x.png)", modified: NOW });
  await store.purge([...store.trash]);
  await new Promise((ok) => setTimeout(ok));
  assert.ok(h.disk.has("assets/x.png") && !h.disk.has("assets/mine.png"));
});

test("过了 30 天的最近删除在载入时清掉，没到的留着", async () => {
  const h = host({ [`.trash/${NOW - 30 * DAY}-old.md`]: "old", [`.trash/${NOW - 28 * DAY}-new.md`]: "new" });
  const { store } = await open(h);
  await new Promise((ok) => setTimeout(ok));
  assert.deepEqual([...h.disk.keys()], [`.trash/${NOW - 28 * DAY}-new.md`]);
  assert.deepEqual(store.trash.map((t) => t.name), ["new.md"]);
});

test("存图片时换了条：接在原来那条末尾，现在这条不动；没换就插在原处", async () => {
  const h = host({ "甲.md": "甲\n", "乙.md": "乙", "assets/a.png": "" }, LAST("甲.md"));
  const { store, ed } = await open(h);
  const doc = store.cur;
  assert.equal(await store.imageName("A.png"), "A-1.png", "避开已有的，不分大小写");
  await store.insertImages(doc, ["a.png"], 1);
  assert.equal(ed.text(), "甲![](assets/a.png)\n");
  await store.leave();
  store.show(byName(store, "乙.md"));
  await store.insertImages(doc, ["b.png"], 1);
  assert.equal(ed.text(), "乙");
  const name = doc.name;
  assert.equal(h.texts()[name], "甲![](assets/a.png)\n![](assets/b.png)");
  assert.equal(h.texts()["乙.md"], "乙");
});

test("正在写的那条被别处改过：不盖它，自己写的另存成一条，之后接着写进新的那条", async () => {
  const h = host({ "甲.md": "甲" });
  const { store, ed } = await open(h);
  ed.insertText("\n这边写的", 1);
  h.disk.set("甲.md", { text: "甲\r\n别处写的\r\n", modified: NOW + 5 });
  assert.equal(await store.flush(), true);
  assert.deepEqual(h.texts(), { "甲.md": "甲\r\n别处写的\r\n", "甲 2.md": "甲\n这边写的" });
  assert.equal(store.cur.name, "甲 2.md");
  assert.equal(byName(store, "甲.md").text, "甲\n别处写的\n", "列表里是它现在的内容");
  ed.insertText("，再写", ed.text().length);
  await store.close();
  assert.deepEqual(h.texts(), { "甲.md": "甲\r\n别处写的\r\n", "甲 2.md": "甲\n这边写的，再写" });
});

test("没被改过、只换了换行、改成了一样的、文件没了：照常写回原来那条", async () => {
  for (const [why, change] of [
    ["没动", () => {}],
    ["换行变成 CRLF", (h) => h.disk.set("甲.md", { text: "甲\r\n乙", modified: NOW + 5 })],
    ["改成了和这边一样的", (h) => h.disk.set("甲.md", { text: "甲\n乙！", modified: NOW + 5 })],
    ["文件没了", (h) => h.disk.delete("甲.md")],
  ]) {
    const h = host({ "甲.md": "甲\n乙" });
    const { store, ed } = await open(h);
    ed.insertText("！", 3);
    change(h);
    assert.equal(await store.flush(), true, why);
    assert.deepEqual(h.texts(), { "甲.md": "甲\n乙！" }, why);
  }
});

test("原来的文件变得读不出来：不盖它，报没存成，内容留在编辑器里", async () => {
  const h = host({ "甲.md": "甲" });
  const { store, ed, error } = await open(h);
  ed.insertText("改", 1);
  h.disk.set("甲.md", { text: null, modified: NOW + 5 });
  assert.equal(await store.flush(), false);
  assert.match(error(), /不是 UTF-8/);
  assert.equal(h.disk.get("甲.md").text, null, "没动");
  assert.equal(ed.text(), "甲改");
  // 关掉再打开：原来那条不列出，写的那份另存了
  await store.close();
  const next = await open(h);
  assert.deepEqual(h.texts(), { "甲.md": null, "甲改.md": "甲改" });
  assert.equal(next.store.unreadable, 1);
});

test("回到窗口：没在写的跟着硬盘变，新放进来的列出来，删掉的去掉；只读变过的", async () => {
  const h = host({ "甲.md": "甲", "乙.md": "乙", "丙.md": "丙", "坏.md": null, "图.txt": "x" }, LAST("甲.md"));
  const { store, ed } = await open(h);
  assert.equal(store.unreadable, 1);
  h.calls.length = 0;
  await store.refresh();
  assert.deepEqual(h.called("read"), [], "都没变过，不读");
  h.disk.set("甲.md", { text: "甲\r\n别处写的", modified: NOW + 50 });
  h.disk.set("乙.md", { text: "乙改", modified: NOW + 51 });
  h.disk.set("丁.md", { text: "丁", modified: NOW + 52 });
  h.disk.set("坏.md", { text: "好了", modified: NOW + 53 });
  h.disk.delete("丙.md");
  await store.refresh();
  assert.deepEqual(Object.fromEntries(store.notes.map((n) => [n.name, n.text])), { "甲.md": "甲\n别处写的", "乙.md": "乙改", "丁.md": "丁", "坏.md": "好了" });
  assert.equal(ed.text(), "甲\n别处写的", "正开着、没改过的那条也换成新的");
  assert.equal(store.unreadable, 0);
  assert.equal(store.dirty(), false);
  await store.close();
  assert.deepEqual(h.called("write"), [], "只是跟着变，不写回去");
});

test("回到窗口时正在写、还没存：编辑器里的不动，存的时候两边都留下", async () => {
  const h = host({ "甲.md": "甲" });
  const { store, ed } = await open(h);
  ed.insertText("\n这边写的", 1);
  h.disk.set("甲.md", { text: "甲\n别处写的", modified: NOW + 50 });
  await store.refresh();
  assert.equal(ed.text(), "甲\n这边写的");
  await store.close();
  assert.deepEqual(h.texts(), { "甲.md": "甲\n别处写的", "甲 2.md": "甲\n这边写的" });
});

test("正开着的那条在别处删掉了：没改过就不写回去；接着写才另存", async () => {
  const h = host({ "甲.md": "甲", "乙.md": "乙" }, LAST("甲.md"));
  const { store, ed } = await open(h);
  h.disk.delete("甲.md");
  await store.refresh();
  assert.equal(ed.text(), "甲");
  assert.equal(await store.leave(), true);
  assert.deepEqual(h.texts(), { "乙.md": "乙" });
  ed.insertText("改", 1);
  await store.close();
  assert.deepEqual(h.texts(), { "乙.md": "乙", "甲改.md": "甲改" });
});
