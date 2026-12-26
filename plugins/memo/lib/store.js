// 备忘录的存取：载入、保存、离开、记录、删除恢复、清图片。不碰页面，宿主接口和编辑器由调用方给（单元测试在 node 里跑）。
//
// 三条规矩：
// - 没存成就不换条。flush、leave 返回存没存成，没成的留在编辑器里。
// - 不盖别人的文件。写之前核对硬盘上的还是不是上次读到、写下的那份，别处改过就不动它，自己的另存成一条；新建一律用 write 的 create（已有同名就不写，换个编号再来）；起名避开文件夹里的全部文件，含读不出内容的。
// - 只删确实是自己这条的。删空的那条，硬盘上的和上次存的一样才删；图片只要有哪条可能提到就不删。
//
// 没存成的内容另外放一份在 helper.db 的 unsaved：[{ name（null = 新的一条）, saved（改之前的内容）, text }]，
// 页面被关掉（面板藏起最多只等半秒）后下次载入时接着存。原来那条没被改过就写回去，否则另存成一条新的；存成了才清掉。

import { L } from "./lang.js";
import { ASSETS, fileNameFor, imageMarkdown, imagesIn, titleOf, uniqueName, unusedImages } from "./notes.js";

const TRASH = ".trash";
export const KEEP_DAYS = 30;
const DAY = 86_400_000;
const TYPING_PAUSE = 300;
// 新建时同名文件已存在，最多换几次名字
const CREATE_TRIES = 20;

// 换行统一成 \n：编辑器里只有 \n，不统一的话记事本存的 \r\n 文件一打开就算「改过」，光标位置也对不上
const unify = (text) => text.replace(/\r\n?/g, "\n");

/**
 * files、db：helper.files、helper.db；ed：编辑器（text、load、insertText、cursor、scrollTop，见 editor/index.js）；
 * onChange()：列表该重画了；onError(e)：存不成（null = 又好了）
 */
export function createStore({ files, db, ed, onChange = () => {}, onError = () => {}, now = Date.now }) {
  // notes：硬盘上的全部 [{ name, text, modified }]；others：文件夹里不在 notes 里的文件名（太大读不出内容的、不是 .md 的）
  let notes = [];
  const others = new Set();
  // others 里太大、读不出内容的 .md（界面上说一声有几个没显示）
  const unreadable = new Set();
  // 上次看到的修改时间（文件名 → 毫秒），refresh 只读变过的
  const seen = new Map();
  // 最近删除：[{ path（.trash/时间-文件名）, name（原来的文件名）, text, modified, deletedAt }]
  let trash = [];
  // 正在编辑的那条：name = null 是还没存过的新备忘录，saved = 上次写进硬盘的内容。换条就换一个对象，改名只改里面的 name
  let cur = { name: null, saved: "" };
  // 不在编辑器里、还没存成的；stored = helper.db 里放着没存成的
  const kept = new Set();
  let stored = false;
  let failed = false;
  let timer;
  // 起过名字的图片（可能还没写进硬盘）
  const images = new Set();

  // 写文件、改名一次只做一个，后来的排在后面
  let last = Promise.resolve();
  function queue(job) {
    const r = last.then(job);
    last = r.catch(() => {});
    return r;
  }

  const names = () => [...notes.map((n) => n.name), ...others];
  const dirty = () => {
    const text = ed.text();
    return !!text.trim() && text !== cur.saved;
  };
  const untouched = () => cur.name === null && !ed.text().trim();
  const fail = (e) => {
    failed = true;
    onError(e);
  };
  const recover = () => {
    if (failed) onError(null);
    failed = false;
  };

  // 文件夹里新冒出来的文件（窗口开着时别的程序放进来的）也避开
  async function refreshNames() {
    for (const f of await files.list().catch(() => [])) if (!notes.some((n) => n.name === f.name)) others.add(f.name);
  }

  // ───────── 保存 ─────────

  // doc 的文件被别处改过（硬盘上的既不是上次的内容，也不是要写的）：不动它，列表里换成它现在的内容，doc 当成还没有文件的，
  // 接着写就另存成一条。文件没了照常写回去；在但读不出来就报错，别盖
  async function yieldTo(doc, text) {
    let disk;
    try {
      disk = unify(await files.read(doc.name));
    } catch (e) {
      if ((await files.list()).some((f) => f.name.toLowerCase() === doc.name.toLowerCase())) throw e;
      return;
    }
    if (disk === doc.saved || disk === text) return;
    const note = notes.find((n) => n.name === doc.name);
    if (note) Object.assign(note, { text: disk, modified: now() });
    Object.assign(doc, { name: null, saved: "" });
  }

  // 把 text 写进 doc 的文件：标题变了跟着改名，没有文件的新建一个。写不成就报错，doc 和 notes 始终和硬盘上的一致
  async function put(doc, text) {
    if (doc.name) await yieldTo(doc, text);
    const pick = () => fileNameFor(titleOf(text), names().filter((n) => n !== doc.name));
    if (doc.name) {
      const [from, want] = [doc.name, pick()];
      // 改名失败（例如别的程序刚建了同名文件）就留在原来的名字里写
      if (want !== from && (await files.rename(from, want).then(() => true, () => false))) {
        doc.name = want;
        const note = notes.find((n) => n.name === from);
        if (note) note.name = want;
      }
      await files.write(doc.name, text);
    } else {
      let name = pick();
      for (let i = 1; (await files.write(name, text, { create: true })) === false; i++) {
        if (i >= CREATE_TRIES) throw new Error(L(`「${name}」已存在`, `"${name}" already exists`));
        others.add(name);
        await refreshNames();
        name = pick();
      }
      doc.name = name;
    }
    doc.saved = text;
    const note = notes.find((n) => n.name === doc.name);
    if (note) Object.assign(note, { text, modified: now() });
    else notes.push({ name: doc.name, text, modified: now() });
  }

  // helper.db 里以前没存成的读进 kept，只读一次
  let recalling = null;
  function recall() {
    recalling ??= db.get("unsaved").then(
      (list) => {
        if (!Array.isArray(list)) return;
        stored = list.length > 0;
        for (const e of list) if (e?.text?.trim()) kept.add({ name: e.name ?? null, saved: e.saved ?? "", text: e.text });
      },
      (e) => {
        recalling = null;
        throw e;
      },
    );
    return recalling;
  }

  // 没存成的放一份在 helper.db；都存好了就清掉。载入以后只发一次调用：页面马上要被关掉时，发出去的宿主照样做完
  async function persist() {
    // 读不出以前的就别写，免得盖掉
    if (!(await recall().then(() => true, () => false))) return;
    const list = [...kept];
    if (dirty()) list.push({ ...cur, text: ed.text() });
    if (!list.length && !stored) return;
    stored = list.length > 0;
    await (stored ? db.set("unsaved", list.map(({ name, saved, text }) => ({ name, saved, text }))) : db.remove("unsaved")).catch(() => {});
  }

  // 给 kept 里的一条找地方存：已经有一条一样的（上次其实写成了）就不用存；原来那条没被改过就写回去；否则另存成一条新的
  async function place(e) {
    const same = notes.find((n) => n.text === e.text);
    if (same) return Object.assign(e, { name: same.name, saved: same.text });
    const base = e.saved && (notes.find((n) => n.name === e.name && n.text === e.saved) ?? notes.find((n) => n.text === e.saved));
    // 原来那条正开着就不动它（编辑器里的不知道文件变了）；它写不进去（只读、一直被占用）也另存，免得一直卡在这一条
    const own = base && base.name !== cur.name;
    if (own) {
      Object.assign(e, { name: base.name, saved: base.text });
      if (await put(e, e.text).then(() => true, () => false)) return;
    }
    Object.assign(e, { name: null, saved: "" });
    try {
      await put(e, e.text);
    } catch (err) {
      if (own) Object.assign(e, { name: base.name, saved: base.text });
      throw err;
    }
  }

  // kept 里的再存一遍，返回第一条存成的
  async function retry() {
    let done = null;
    for (const e of [...kept]) {
      try {
        await place(e);
        kept.delete(e);
        done ??= e;
      } catch (err) {
        fail(err);
      }
    }
    return done;
  }

  async function write() {
    if (!dirty()) {
      if (kept.size) {
        await retry();
        await persist();
        onChange();
      }
      if (!kept.size) recover();
      return true;
    }
    const doc = cur;
    let ok = true;
    try {
      await put(doc, ed.text());
      failed = false;
      onError(null);
      if (doc === cur) remember();
      await retry();
    } catch (e) {
      ok = false;
      fail(e);
    }
    if (!ok || stored) await persist();
    onChange();
    return ok;
  }

  // 编辑器里的内容写进硬盘，返回存没存成；空的不写（离开时再处理），算存成
  function flush() {
    clearTimeout(timer);
    return queue(write);
  }

  // 内容变了：停止打字一会儿再存
  function edited() {
    clearTimeout(timer);
    timer = setTimeout(flush, TYPING_PAUSE);
  }

  const remember = () => db.set("last", { name: cur.name, cursor: ed.cursor(), scroll: ed.scrollTop() }).catch(() => {});

  // 删空的那条：删掉文件（空的没什么可找回的）。硬盘上的和上次存的不一样（别处改过）、读不了就留着
  async function dropBlank() {
    const doc = cur;
    const emptied = () => doc === cur && doc.name && doc.saved.trim() && !ed.text().trim();
    if (!emptied()) return;
    try {
      const text = unify(await files.read(doc.name));
      if (text !== doc.saved) {
        const note = notes.find((n) => n.name === doc.name);
        if (note) note.text = text;
        return;
      }
      if (!emptied()) return;
      await files.remove(doc.name);
    } catch {
      return;
    }
    notes = notes.filter((n) => n.name !== doc.name);
    Object.assign(doc, { name: null, saved: "" });
  }

  // 离开这一条（换一条、新建、关掉页面）前：存好；写过又删空的删掉；记下光标位置。
  // 返回 false = 没存成，别换条。存的时候又打了字就再存一次
  async function leave() {
    do {
      if (!(await flush())) return false;
      if (cur.name && !ed.text().trim()) await queue(dropBlank);
      if (cur.name) await remember();
    } while (dirty());
    if (stored) await persist();
    return true;
  }

  // 页面要被关掉：没存的先放进 helper.db 再存。文件被占用时宿主会重试两秒多，等不到结果页面就没了
  async function close() {
    if (dirty() || kept.size) persist();
    return leave();
  }

  // ───────── 载入、打开 ─────────

  // 显示一条（不先存旧的，调用方负责先 leave）；cursor 不写就是末尾
  function show(note, cursor, scroll = 0) {
    ed.load(note.text, cursor, scroll);
    cur = { name: note.name, saved: note.text };
    if (stored) persist();
    onChange();
    remember();
  }

  function showBlank() {
    ed.load("");
    cur = { name: null, saved: "" };
    if (stored) persist();
    onChange();
  }

  // 把 kept 里没存成的一条放进编辑器接着写
  function showKept(e) {
    ed.load(e.text);
    kept.delete(e);
    cur = e;
    persist();
    onChange();
  }

  // helper.db 读不出来不碍事（persist 不会去盖它），备忘录照样列出来。
  // 读硬盘上的全部，接着存上次没存成的，打开一条：刚存回来的 → 上次那条 → 最新的。载入期间已经在写了就不换
  async function load() {
    const [all, trashed, lastOpen] = await Promise.all([
      files.list({ withText: true }),
      files.list({ dir: TRASH, withText: true }),
      db.get("last").catch(() => null),
      recall().catch(() => {}),
    ]);
    for (const f of all) {
      // 载入期间存的（如「记到备忘录」），用手上的
      if (notes.some((n) => n.name === f.name)) continue;
      seen.set(f.name, f.modified);
      const md = f.name.toLowerCase().endsWith(".md");
      if (f.text != null && md) notes.push({ name: f.name, text: unify(f.text), modified: f.modified });
      else others.add(f.name);
      if (f.text == null && md) unreadable.add(f.name);
    }
    // 最近删除：文件名是「删除时间-原来的文件名」；到期的直接删掉（连同没有别的备忘录在用的图片）
    const entries = trashed.flatMap((f) => {
      const m = /^(\d+)-(.+)$/.exec(f.name);
      return m && f.text != null ? [{ path: `${TRASH}/${f.name}`, name: m[2], text: unify(f.text), modified: f.modified, deletedAt: Number(m[1]) }] : [];
    });
    const expired = entries.filter((t) => now() - t.deletedAt > KEEP_DAYS * DAY);
    trash = entries.filter((t) => !expired.includes(t));
    if (expired.length) purge(expired);

    const restored = kept.size ? await queue(retry) : null;
    if (stored) await persist();
    if (!kept.size && !dirty()) recover();
    if (!untouched()) return onChange();
    const [stuck] = kept;
    if (stuck) return showKept(stuck);
    const at = (name) => notes.find((n) => n.name === name);
    const open = at(restored?.name) ?? at(lastOpen?.name) ?? [...notes].sort((a, b) => b.modified - a.modified)[0];
    if (!open) onChange();
    else if (open.name === lastOpen?.name) show(open, lastOpen.cursor, lastOpen.scroll);
    else show(open);
  }

  // 回到窗口时调：别的程序改过、新放进来、删掉的跟着更新。正在写、还没存的那条不动编辑器（存的时候见 yieldTo）。只读修改时间变过的
  const refresh = () =>
    queue(async () => {
      const all = await files.list().catch(() => null);
      if (!all) return;
      let changed = false;
      const gone = new Set([...notes.map((n) => n.name), ...unreadable].map((n) => n.toLowerCase()));
      for (const f of all) {
        gone.delete(f.name.toLowerCase());
        if (seen.get(f.name) === f.modified) continue;
        seen.set(f.name, f.modified);
        if (!f.name.toLowerCase().endsWith(".md")) {
          others.add(f.name);
          continue;
        }
        const text = await files.read(f.name).then(unify, () => null);
        const note = notes.find((n) => n.name.toLowerCase() === f.name.toLowerCase());
        if (note ? note.text === text : text === null && unreadable.has(f.name)) continue;
        changed = true;
        if (text === null) {
          // 变得读不出来了：正开着的留着，存的时候再说
          if (note && note.name !== cur.name) notes = notes.filter((n) => n !== note);
          others.add(f.name);
          unreadable.add(f.name);
          continue;
        }
        others.delete(f.name);
        unreadable.delete(f.name);
        const clean = note && note.name === cur.name && ed.text() === cur.saved;
        if (note) Object.assign(note, { text, modified: f.modified });
        else notes.push({ name: f.name, text, modified: f.modified });
        if (clean) {
          ed.load(text, ed.cursor(), ed.scrollTop());
          cur.saved = text;
        }
      }
      if (gone.size) {
        changed = true;
        const left = (name) => !gone.has(name.toLowerCase());
        notes = notes.filter((n) => left(n.name));
        for (const n of [...others]) if (!left(n)) others.delete(n);
        for (const n of [...unreadable]) if (!left(n)) unreadable.delete(n);
        // 正开着的文件没了：字留在编辑器里，没再改就不写回去（同挪进最近删除）
        if (cur.name && !left(cur.name)) cur = { name: null, saved: cur.saved };
      }
      if (changed) onChange();
    });

  // 记一条新的，不动编辑器，也不用等载入。返回的东西存成后 name 是文件名；没存成的 name 是 null，留着下次再存
  async function capture(text) {
    const e = { name: null, saved: "", text: unify(text) };
    kept.add(e);
    await queue(async () => {
      if (!kept.has(e)) return;
      try {
        await put(e, e.text);
        kept.delete(e);
      } catch (err) {
        fail(err);
      }
      if (kept.has(e) || stored) await persist();
    });
    return e;
  }

  // 离开正在编辑的，打开 capture 记下的那条；正在编辑的存不成就不换
  async function openCaptured(e) {
    if (cur === e || !(await leave())) return onChange();
    const note = notes.find((n) => n.name === e.name);
    if (note) show(note);
    else if (kept.has(e)) showKept(e);
  }

  // ───────── 删除、恢复 ─────────

  // 挪进最近删除，返回那一条；挪不动就报错
  const toTrash = (note) =>
    queue(async () => {
      const deletedAt = now();
      const entry = { path: `${TRASH}/${deletedAt}-${note.name}`, name: note.name, text: note.text, modified: note.modified, deletedAt };
      await files.rename(note.name, entry.path);
      notes = notes.filter((n) => n !== note);
      trash.unshift(entry);
      // 正在编辑的已经没有文件了，别再写回原来的名字
      if (cur.name === note.name) cur = { name: null, saved: cur.saved };
      return entry;
    });

  // 挪回原来的名字（被占了就按标题另起一个），返回那一条；挪不动就报错
  const restore = (entry) =>
    queue(async () => {
      const taken = (name) => names().some((n) => n.toLowerCase() === name.toLowerCase());
      const pick = () => (taken(entry.name) ? fileNameFor(titleOf(entry.text), names()) : entry.name);
      let name = pick();
      try {
        await files.rename(entry.path, name);
      } catch (e) {
        await refreshNames();
        if (!taken(name)) throw e;
        name = pick();
        await files.rename(entry.path, name);
      }
      trash = trash.filter((t) => t !== entry);
      const note = { name, text: entry.text, modified: entry.modified };
      notes.push(note);
      return note;
    });

  // 永久删掉最近删除里的几条，用到的图片随后清掉；删不掉的留在里面，返回第一个错误
  async function purge(entries) {
    const results = await Promise.allSettled(entries.map((t) => files.remove(t.path)));
    const gone = entries.filter((_, i) => results[i].status === "fulfilled");
    trash = trash.filter((t) => !gone.includes(t));
    cleanImages(gone.map((t) => t.text));
    return results.find((r) => r.status === "rejected")?.reason;
  }

  // ───────── 图片 ─────────

  // 永久删掉的备忘录（texts 是它们的内容）用到的图片：别的备忘录（含最近删除里的、没存的）都没提到才删。
  // 重新读一遍硬盘上的：别的窗口、别的程序可能刚写过；有一条读不出内容就都不删
  async function cleanImages(texts) {
    const paths = new Set(texts.flatMap((t) => [...imagesIn(t)]));
    if (!paths.size) return;
    const lists = await Promise.all([files.list({ withText: true }), files.list({ dir: TRASH, withText: true })]).catch(() => null);
    if (!lists) return;
    const onDisk = [...lists[0].filter((f) => f.name.toLowerCase().endsWith(".md")), ...lists[1]].map((f) => f.text);
    if (onDisk.some((t) => t == null)) return;
    const using = [ed.text(), ...[...notes, ...trash, ...kept].map((n) => n.text), ...onDisk];
    await Promise.allSettled(unusedImages(paths, using).map((p) => files.remove(p)));
  }

  // 给要存的图片起名：避开 assets/ 里已有的、正在存的
  async function imageName(name) {
    const taken = (await files.list({ dir: ASSETS })).map((f) => f.name);
    const free = uniqueName(name, [...taken, ...images]);
    images.add(free);
    return free;
  }

  // 图片存好了，插进 doc（开始存图时的 cur）的 pos 处，不写就是光标处。存的时候已经换到别的条了：接在原来那条的末尾
  async function insertImages(doc, saved, pos) {
    const md = saved.map(imageMarkdown).join("\n");
    const inEditor = () => {
      if (doc !== cur && (!doc.name || doc.name !== cur.name)) return false;
      ed.insertText(md, doc === cur ? pos : undefined);
      return true;
    };
    if (inEditor()) return;
    await queue(async () => {
      if (inEditor()) return;
      const note = notes.find((n) => n.name === doc.name);
      const e = note ? { name: note.name, saved: note.text, text: `${note.text.replace(/\n+$/, "")}\n${md}` } : { name: null, saved: "", text: md };
      try {
        await put(e, e.text);
      } catch (err) {
        kept.add(e);
        fail(err);
        await persist();
      }
      onChange();
    });
  }

  return {
    get notes() {
      return notes;
    },
    get unreadable() {
      return unreadable.size;
    },
    get trash() {
      return trash;
    },
    get cur() {
      return cur;
    },
    dirty, edited, flush, leave, close, load, refresh, show, showBlank, capture, openCaptured, toTrash, restore, purge, imageName, insertImages,
  };
}
