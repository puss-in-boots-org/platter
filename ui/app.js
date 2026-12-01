// Platter's main window: shelves and crates on the left, the record crate
// (or a wall of sleeves) in the middle, the turntable deck on the right.
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const nowSecs = () => Math.floor(Date.now() / 1000);

const S = { games: [], launchers: [], lib: makeLib({}), playing: null, autostart: false, shelf: "all", q: "", focus: null, list: [], pending: null, listKey: "" };
let prefs = S.lib.prefs;

const SHELVES = [
  { id: "all", name: "All records", sym: "◉" },
  { id: "rotation", name: "Heavy rotation", sym: "♫" },
  { id: "recent", name: "Recently spun", sym: "↺" },
  { id: "fav", name: "Favourites", sym: "★" },
  // Shown only while they hold something.
  { id: "pressings", name: "New pressings", sym: "⤓", optional: true },
  { id: "sealed", name: "Sealed", sym: "▣", optional: true },
  { id: "pass", name: "Game Pass", sym: "✦", optional: true },
];
const sealed = (g) => g.state === "sealed";
/// Installed records only: what counts, exports and plays.
const onShelf = (g) => !sealed(g) && !S.lib.isHidden(g);
const SORTS = { az: "A–Z", recent: "Last spun", played: "Most played", launcher: "By launcher" };
const ORDER = Object.keys(LAUNCHERS);

// ------------------------------------------------------------------ data

async function load(rescan = false) {
  apply(await invoke("snapshot", { rescan }));
}

function apply(s) {
  Object.assign(S, { games: s.games, launchers: s.launchers, lib: makeLib(s.lib), playing: s.playing, autostart: s.autostart });
  prefs = S.lib.prefs;
  sound.enabled = prefs.sound;
  if (S.pending && S.playing && S.playing.id === S.pending.id) S.pending = null;
  render();
}

let prefsT;
function savePrefs() {
  clearTimeout(prefsT);
  prefsT = setTimeout(() => invoke("set_prefs", { prefs }).catch(() => {}), 300);
}

function inShelf(g, shelf) {
  const { lib } = S;
  if ((shelf === "bsides") !== lib.isHidden(g)) return false;
  // Owned-but-not-installed records live on their own shelf.
  // Game Pass's catalogue gets a shelf of its own so Sealed stays yours.
  if (sealed(g)) return shelf === (g.pass ? "pass" : "sealed") || shelf === "bsides";
  if (shelf === "sealed" || shelf === "pass") return false;
  if (shelf === "pressings") return g.state === "update" || g.state === "installing";
  if (LAUNCHERS[shelf]) return g.launcher === shelf;
  if (shelf === "fav") return lib.fav.has(g.id);
  if (shelf === "recent") return lib.stat(g.id).last > 0;
  if (shelf === "rotation") return lib.stat(g.id).secs > 0;
  return true;
}

/// "cod" finds Call of Duty; "steam" finds Steam's records.
function matches(g, q) {
  const n = g.name.toLowerCase();
  const initials = n.split(/[\s:\-]+/).filter(Boolean).map((w) => w[0]).join("");
  return n.includes(q) || initials.startsWith(q) || launcherOf(g).name.toLowerCase().includes(q);
}

function computeList() {
  const { lib } = S, q = S.q.trim().toLowerCase();
  // Digging through All also turns up sealed records.
  const dug = (g) => q && S.shelf === "all" && sealed(g) && !lib.isHidden(g);
  const v = S.games.filter((g) => (inShelf(g, S.shelf) || dug(g)) && (!q || matches(g, q)));
  const sort = S.shelf === "recent" ? "recent" : S.shelf === "rotation" ? "played" : prefs.sort;
  const az = (a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true });
  const by = {
    az,
    recent: (a, b) => lib.stat(b.id).last - lib.stat(a.id).last || az(a, b),
    played: (a, b) => lib.stat(b.id).secs - lib.stat(a.id).secs || az(a, b),
    launcher: (a, b) => ORDER.indexOf(a.launcher) - ORDER.indexOf(b.launcher) || az(a, b),
  };
  return v.sort(by[sort] || az);
}

const focused = () => S.list.find((g) => g.id === S.focus);
const shelfName = (id) => (SHELVES.find((s) => s.id === id) || { name: id === "bsides" ? "B-sides" : (LAUNCHERS[id] || {}).name || "" }).name;

// ---------------------------------------------------------------- render

function render() {
  const list = computeList();
  const key = `${S.shelf}|${S.q}|${prefs.sort}|${prefs.view}`;
  const swapped = key !== S.listKey;
  S.listKey = key;
  S.list = list;
  if (!list.some((g) => g.id === S.focus)) {
    // A sealed record that just started downloading follows into New pressings.
    const was = S.games.find((g) => g.id === S.focus);
    if (S.shelf === "sealed" && was && (was.state === "installing" || was.state === "update")) {
      S.shelf = "pressings";
      return render();
    }
    S.focus = list[0] ? list[0].id : null;
  }
  document.body.classList.toggle("spinning", !!S.playing);
  renderRail();
  renderView(swapped);
  renderFocus();
}

function renderRail() {
  const count = (id) => S.games.filter((g) => inShelf(g, id)).length;
  $("#shelves").innerHTML = SHELVES.map((s) => [s, count(s.id)])
    .filter(([s, n]) => !s.optional || n || S.shelf === s.id)
    .map(([s, n]) => `<button class="shelf${S.shelf === s.id ? " on" : ""}" data-shelf="${s.id}"><span class="sym">${s.sym}</span>${s.name}<span class="n">${n}</span></button>`)
    .join("");
  const installed = new Set(S.launchers.map((l) => l.id));
  const ids = ORDER.filter((id) => installed.has(id) || S.games.some((g) => g.launcher === id));
  let html = ids
    .map((id) => {
      const L = LAUNCHERS[id], n = count(id);
      const open = installed.has(id) ? `<span class="open" data-open="${id}" title="Open ${esc(L.name)}">${ICONS.external}</span>` : "";
      return `<button class="shelf${n ? "" : " empty"}${S.shelf === id ? " on" : ""}" data-shelf="${id}" style="--lc:${L.color}"><span class="tab"></span>${esc(L.name)}<span class="n">${n}</span>${open}</button>`;
    })
    .join("");
  const b = count("bsides");
  if (b || S.shelf === "bsides") html += `<button class="shelf${S.shelf === "bsides" ? " on" : ""}" data-shelf="bsides" style="--lc:#6b6b70"><span class="sym">◐</span>B-sides<span class="n">${b}</span></button>`;
  $("#crates").innerHTML = html;
  $("#crate-note").textContent = `${installed.size} launcher${installed.size === 1 ? "" : "s"}`;
  $("#mini-btn").classList.toggle("on", !!(S.lib.raw.mini && S.lib.raw.mini.open));
  renderNow();
}

function renderNow() {
  const box = $("#now"), p = S.playing, g = p && S.games.find((x) => x.id === p.id);
  box.hidden = !g;
  if (!g) return (box.dataset.id = "");
  if (box.dataset.id !== g.id) {
    box.dataset.id = g.id;
    box.innerHTML = "";
    box.append(vinyl(g));
    box.insertAdjacentHTML("beforeend", `<div><small>Now spinning</small><b>${esc(g.name)}</b><span class="t"></span></div>`);
  }
  box.querySelector(".t").textContent = clock(Math.max(0, nowSecs() - p.since));
}

function renderView(swapped) {
  const has = S.list.length > 0, wall = prefs.view === "wall";
  $("#crate").hidden = wall || !has;
  $("#wall").hidden = !wall || !has;
  $("#hints").hidden = !has;
  $("#empty").hidden = has;
  $$("#view button").forEach((b) => b.classList.toggle("on", b.dataset.v === prefs.view));
  const fixed = S.shelf === "recent" || S.shelf === "rotation";
  $("#sort").textContent = fixed ? SORTS[S.shelf === "recent" ? "recent" : "played"] : SORTS[prefs.sort];
  $("#sort").disabled = fixed;
  $("#crate-label").textContent = shelfName(S.shelf);
  if (!has) renderEmpty();
  else if (wall) renderWall(swapped);
  else renderCrate(swapped);
}

function renderEmpty() {
  const box = $("#empty"), L = LAUNCHERS[S.shelf];
  let msg, btn = "";
  if (S.q) [msg, btn] = [`Nothing in here matches “${esc(S.q)}”.`, `<button class="chip" data-do="clear">Clear the search</button>`];
  else if (L && S.launchers.some((l) => l.id === S.shelf)) [msg, btn] = [`${esc(L.name)} is installed, but it hasn't installed any games yet.`, `<button class="chip" data-open="${S.shelf}">Open ${esc(L.name)}</button>`];
  else if (S.shelf === "fav") msg = "No favourites yet. Press Ctrl+D on any record to star it.";
  else if (S.shelf === "recent" || S.shelf === "rotation") msg = "Play something from Platter and it shows up here.";
  else if (S.shelf === "sealed") msg = "Nothing sealed: every game you've played is installed.";
  else if (S.shelf === "pass") msg = "Open the Xbox app once so it lists the Game Pass catalogue, then rescan.";
  else if (S.shelf === "pressings") msg = "No updates or downloads running.";
  else [msg, btn] = ["No records found. Add one by hand, or rescan.", `<button class="chip" data-do="add">Add a record</button>`];
  box.innerHTML = "";
  box.append(vinyl());
  box.insertAdjacentHTML("beforeend", `<b>Empty crate</b><span>${msg}</span><br>${btn}`);
  $("#m-crate").textContent = shelfName(S.shelf);
  $("#m-pos").textContent = "0 records";
}

// ----------------------------------------------------------------- crate

const slots = new Map();

/// Where a sleeve sits, `d` records from the one in your hands: behind it
/// they stand back in the crate, in front of it they're flipped toward you.
function slotTransform(d) {
  if (d === 0) return "translate3d(0, -44px, 70px) rotateX(-3deg)";
  if (d > 0) return `translate3d(0, ${-30 - d * 25}px, ${-d * 40}px) rotateX(6deg)`;
  // Flipped records fall forward over the front wall and out of sight.
  return `translate3d(0, 30px, ${150 - d * 10}px) rotateX(-84deg)`;
}

function place(s, d) {
  const gone = d > 9 || d < 0;
  s.style.transform = slotTransform(d);
  s.style.filter = d === 0 ? "none" : d > 0 ? `brightness(${Math.max(0.22, 1 - d * 0.09)})` : "brightness(0.42)";
  s.style.opacity = gone ? 0 : 1;
  s.style.pointerEvents = gone ? "none" : "";
}

function renderCrate(swapped) {
  const inner = $(".crate-inner");
  if (swapped) {
    for (const s of slots.values()) s.remove();
    slots.clear();
  }
  const i = Math.max(0, S.list.findIndex((g) => g.id === S.focus));
  const keep = new Set();
  S.list.forEach((g, k) => {
    const d = k - i;
    if (d < -5 || d > 11) return;
    keep.add(g.id);
    let s = slots.get(g.id);
    // A record whose download state moved gets a fresh sleeve.
    if (s && s.dataset.state !== stateWord(g)) {
      s.replaceChild(sleeve(g), s.querySelector(".sleeve"));
      s.dataset.state = stateWord(g);
    }
    if (!s) {
      s = el("div", "slot");
      s.dataset.id = g.id;
      s.dataset.state = stateWord(g);
      s.append(vinyl(g), sleeve(g));
      slots.set(g.id, s);
      inner.append(s);
      // Enter from further back (a new crate rises in, record by record).
      s.style.transition = "none";
      place(s, swapped ? d + 7 : d + (d < 0 ? -1 : 1));
      s.style.opacity = 0;
      s.getBoundingClientRect();
      if (swapped) {
        s.style.transition = `transform .7s var(--ease) ${Math.max(0, d) * 35}ms, filter .7s, opacity .5s ${Math.max(0, d) * 35}ms`;
        setTimeout(() => (s.style.transition = ""), 1100);
      } else s.style.transition = "";
    }
    place(s, d);
    s.classList.toggle("focus", d === 0);
    s.classList.toggle("playing", !!S.playing && S.playing.id === g.id);
  });
  for (const [id, s] of slots) if (!keep.has(id)) (s.remove(), slots.delete(id));
}

// ------------------------------------------------------------------ wall

function renderWall(swapped) {
  const wall = $("#wall"), ids = S.list.map((g) => g.id + stateWord(g)).join("|");
  if (swapped || wall.dataset.ids !== ids) {
    wall.dataset.ids = ids;
    wall.innerHTML = "";
    for (const g of S.list) {
      const c = el("button", "card");
      c.dataset.id = g.id;
      const box = el("div", "art-box");
      box.append(vinyl(g), sleeve(g));
      c.append(box);
      c.insertAdjacentHTML("beforeend", `<div class="cap"><b>${esc(g.name)}</b><span style="--lc:${launcherOf(g).color}"><i></i>${esc(launcherOf(g).name)}${stateWord(g) ? ` · <em>${stateWord(g)}</em>` : ""}</span></div>`);
      wall.append(c);
    }
  }
  for (const c of wall.children) {
    c.classList.toggle("focus", c.dataset.id === S.focus);
    c.classList.toggle("playing", !!S.playing && S.playing.id === c.dataset.id);
  }
}

// ----------------------------------------------------------- focus + deck

function setFocus(id, flip = true) {
  if (!id || id === S.focus) return;
  S.focus = id;
  if (flip && prefs.view === "crate") sound.flip();
  renderView(false);
  renderFocus();
  if (prefs.view === "wall") {
    const c = $(`#wall .card[data-id="${CSS.escape(id)}"]`);
    if (c) c.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }
}

function step(n) {
  const i = S.list.findIndex((g) => g.id === S.focus);
  const j = Math.min(S.list.length - 1, Math.max(0, i + n));
  if (j !== i && S.list[j]) setFocus(S.list[j].id);
}

function renderFocus() {
  const g = focused();
  $("#deck").style.visibility = g ? "" : "hidden";
  if (!g) {
    $("#m-title").textContent = "";
    $("#m-meta").innerHTML = "";
    return;
  }
  const L = launcherOf(g), idx = S.list.indexOf(g);
  $("#m-crate").textContent = shelfName(S.shelf);
  $("#m-pos").textContent = `${idx + 1} of ${S.list.length}`;
  const t = $("#m-title");
  if (t.textContent !== g.name) {
    t.textContent = g.name;
    t.title = g.name;
    fitTitle();
    t.classList.remove("swap");
    void t.offsetWidth;
    t.classList.add("swap");
  }
  const pills = [`<span class="pill" style="--lc:${L.color}"><i></i>${esc(L.name)}</span>`, `<span class="pill mono">${esc(catalog(g))}</span>`];
  if (S.lib.fav.has(g.id)) pills.push(`<span class="pill fav">★ Favourite</span>`);
  if (S.lib.isHidden(g)) pills.push(`<span class="pill">B-side</span>`);
  if (g.tool) pills.push(`<span class="pill">Tool</span>`);
  if (g.pass && !sealed(g)) pills.push(`<span class="pill pass">Game Pass</span>`);
  if (stateWord(g)) pills.push(`<span class="pill state">${stateWord(g)}</span>`);
  $("#m-meta").innerHTML = pills.join("");
  roomLight(g);
  renderDeck(g);
}

/// Long titles shrink to the space left of the deck (an ellipsis below 30 px).
function fitTitle() {
  const t = $("#m-title");
  t.style.fontSize = "";
  if (t.scrollWidth <= t.clientWidth + 1) return;
  const size = parseFloat(getComputedStyle(t).fontSize);
  t.style.fontSize = Math.max(30, Math.floor((size * t.clientWidth) / t.scrollWidth)) + "px";
}
addEventListener("resize", fitTitle);

let roomFlip = 0;
function roomLight(g) {
  const layers = $$(".room-art"), url = ambientUrl(g) || "";
  if (layers[roomFlip % 2].dataset.url === url && url) return;
  const cur = layers[roomFlip % 2], nxt = layers[++roomFlip % 2];
  nxt.dataset.url = url;
  nxt.style.backgroundImage = url ? `url("${url}")` : "none";
  tintOf(g).then(([h, s]) => {
    if (!url) nxt.style.backgroundImage = `radial-gradient(circle at 70% 40%, hsl(${h} ${s}% 42%), transparent 65%)`;
    $(".plinth").style.setProperty("--deck-glow", `hsl(${h} ${s}% 50% / .55)`);
  });
  nxt.classList.add("on");
  cur.classList.remove("on");
}

let deckVinyl = null, deckId = null, tt = null;
function renderDeck(g) {
  const plinth = $(".plinth"), L = launcherOf(g), lib = S.lib;
  if (deckId !== g.id) {
    const old = deckVinyl;
    if (old) {
      old.classList.add("leaving");
      setTimeout(() => old.remove(), 700);
    }
    const v = vinyl(g);
    v.classList.add("arriving");
    $(".platter").append(v);
    requestAnimationFrame(() => requestAnimationFrame(() => v.classList.remove("arriving")));
    deckVinyl = v;
    deckId = g.id;
    tt = turntable(v.querySelector(".disc"));
  }
  const playing = !!S.playing && S.playing.id === g.id, cue = !playing && !!S.pending && S.pending.id === g.id;
  const press = pressing(g);
  plinth.classList.toggle("on", playing);
  plinth.classList.toggle("cue", cue);
  // A download cuts the record's grooves from the rim inward; a sealed one is a blank.
  plinth.classList.toggle("cut", press.cutting && !playing);
  deckVinyl.classList.toggle("cutting", press.cutting || press.sealed);
  deckVinyl.style.setProperty("--cut", press.sealed ? 0 : press.p);
  tt.spin(playing || cue || press.moving);
  deckLive(g);

  const btn = $("#play");
  const [cls, icon, text] = playing
    ? [" state-on", "dots", "Now spinning"]
    : cue
      ? [" state-cue", "dots", "Cueing up"]
      : press.sealed
        ? [" state-sealed", ICONS.download, S.confirm === g.id ? "Download now?" : "Unwrap · install"]
        : g.state === "installing"
          ? [" state-cue", "dots", press.total ? `Pressing ${Math.floor(press.p * 100)}%` : "Pressing"]
          : ["", ICONS.play, "Drop the needle"];
  btn.className = "needle-btn" + cls;
  btn.querySelector(".nb-icon").innerHTML = icon === "dots" ? '<span class="groove-dots"><i></i><i></i><i></i></span>' : icon;
  btn.querySelector(".nb-text").textContent = text;

  const st = lib.stat(g.id);
  $("#d-stats").innerHTML = `<div><dt>Spin time</dt><dd>${fmtDuration(st.secs)}</dd></div><div><dt>Last spun</dt><dd>${ago(st.last)}</dd></div><div><dt>Drops</dt><dd>${st.plays || 0}</dd></div>`;

  const fav = lib.fav.has(g.id), hidden = lib.isHidden(g);
  // Steam says when an update waits; Xbox and Epic keep that to themselves.
  // Xbox updates go through the Store's install API: Platter starts them itself.
  const store = g.launcher === "xbox" && g.store_id && !press.sealed;
  const upd = g.launcher === "steam" ? (g.state === "update" || g.state === "installing" ? "Update in Steam" : null) : g.launcher === "epic" ? "Check for updates" : g.launcher === "xbox" && g.state === "installing" ? "Store downloads" : null;
  const acts = [
    ["fav", ICONS.star, fav ? "Starred" : "Star", fav ? " on" : ""],
    store && !g.state ? ["store", ICONS.download, "Check for updates"] : null,
    store && g.state === "update" && !press.moving ? ["store", ICONS.download, "Update now", " on"] : null,
    upd && !press.sealed ? ["updates", ICONS.download, upd, g.state === "update" ? " on" : ""] : null,
    !press.sealed && (g.dir || g.exe) ? ["folder", ICONS.folder, "Folder"] : null,
    press.sealed || g.state === "installing" ? null : ["shortcut", ICONS.shortcut, "Desktop shortcut"],
    ["bside", hidden ? ICONS.unbside : ICONS.bside, hidden ? "Bring back" : "B-side"],
    S.launchers.some((l) => l.id === g.launcher) ? ["launcher", ICONS.external, `Open ${L.name}`] : null,
    g.launcher === "custom" ? ["remove", ICONS.trash, "Remove", " danger"] : null,
  ].filter(Boolean);
  $("#d-actions").innerHTML = acts.map(([a, icon, label, cls = ""]) => `<button class="act${cls}" data-act="${a}">${icon}${esc(label)}</button>`).join("");
}

/// The parts of the deck that move every second: status line, tonearm.
function deckLive(g) {
  const playing = !!S.playing && S.playing.id === g.id, cue = !playing && !!S.pending && S.pending.id === g.id;
  const status = $("#d-status"), other = S.playing && !playing && S.games.find((x) => x.id === S.playing.id);
  if (playing) {
    const secs = Math.max(0, nowSecs() - S.playing.since);
    status.innerHTML = `<b>● Now spinning</b> ${clock(secs)}`;
    // The arm creeps across the record over the first hour of a session.
    $(".plinth").style.setProperty("--arm-angle", `${17 + Math.min(13, (secs / 3600) * 13)}deg`);
  } else if (cue) {
    status.innerHTML = `Cueing up through ${esc(launcherOf(g).name)}…`;
    $(".plinth").style.setProperty("--arm-angle", "15.5deg");
  } else if (g.state) {
    const p = pressing(g), pct = `${Math.floor(p.p * 100)}% of ${fmtBytes(p.total)}`;
    status.innerHTML =
      g.state === "sealed" ? (g.pass ? "On Game Pass · not installed" : `Sealed · owned on ${esc(launcherOf(g).name)}, not installed`)
      : g.state === "installing" ? (p.total ? `<b>Pressing</b> ${pct}` : `<b>Pressing</b> in ${esc(launcherOf(g).name)}`)
      : p.moving ? `<b>Pressing the update</b> ${pct}`
      : `New pressing waiting${p.total ? ` · ${fmtBytes(p.total - p.done)}` : ""}`;
    // The cutting stylus rides the groove it's cutting: rim (15.5deg) to label (30deg).
    $(".plinth").style.setProperty("--arm-angle", `${15.5 + p.p * 14.5}deg`);
  } else if (other) status.innerHTML = `Spinning elsewhere: <button data-goto="${esc(other.id)}">${esc(other.name)}</button>`;
  else if (S.lib.isHidden(g)) status.textContent = "B-side · hidden from your crates";
  else status.textContent = `Ready · ${launcherOf(g).name}`;
}

// --------------------------------------------------------------- actions

async function play(g = focused()) {
  if (!g) return;
  if (S.playing && S.playing.id === g.id) return toast(`${g.name} is already spinning.`);
  if (g.state === "installing") return act("updates", g);
  if (sealed(g)) {
    // The Store downloads straight away (no dialog of its own), so ask once.
    const store = g.launcher === "xbox" && g.store_id;
    if (store && S.confirm !== g.id) {
      S.confirm = g.id;
      setTimeout(() => {
        if (S.confirm !== g.id) return;
        S.confirm = null;
        const f = focused();
        if (f) renderDeck(f);
      }, 4000);
      return renderDeck(g);
    }
    S.confirm = null;
    // Otherwise installing hands over to the launcher's own install page.
    try {
      await invoke("launch", { id: g.id });
      sound.flip();
      toast(store ? `Downloading ${g.name} through the Microsoft Store.` : g.launcher === "steam" ? `Steam's install dialog for ${g.name} is open. The record moves to your crate once it starts downloading.` : `${launcherOf(g).name} is open on ${g.name}: press Install there.`);
    } catch (e) {
      toast(String(e), true);
    }
    return;
  }
  S.pending = { id: g.id };
  sound.needle();
  renderDeck(g);
  try {
    await invoke("launch", { id: g.id });
  } catch (e) {
    S.pending = null;
    renderDeck(g);
    return toast(String(e), true);
  }
  // Launchers can take a while; give up on the cue after 90 s.
  setTimeout(() => {
    if (S.pending && S.pending.id === g.id) {
      S.pending = null;
      const f = focused();
      if (f) renderDeck(f);
    }
  }, 90000);
}

async function act(a, g) {
  try {
    if (a === "fav") await invoke("set_flag", { id: g.id, flag: "fav", on: !S.lib.fav.has(g.id) });
    else if (a === "bside") {
      const on = !S.lib.isHidden(g);
      await invoke("set_flag", { id: g.id, flag: "hidden", on });
      toast(on ? `${g.name} moved to B-sides.` : `${g.name} is back in its crate.`);
    } else if (a === "store") {
      await invoke("store_update", { id: g.id });
      toast(`Asking the Microsoft Store about ${g.name}…`);
    } else if (a === "updates") {
      await invoke("open_updates", { launcher: g.launcher });
      toast(g.launcher === "epic" ? "Epic's library is open: updates show on the game's tile." : `${launcherOf(g).name}'s downloads and updates are open.`);
    } else if (a === "folder") await invoke("reveal", { id: g.id });
    else if (a === "launcher") await invoke("open_launcher", { id: g.launcher });
    else if (a === "shortcut") {
      await invoke("shortcuts", { ids: [g.id], place: "Desktop" });
      toast(`Shortcut for ${g.name} is on your desktop.`);
    } else if (a === "remove") {
      await invoke("remove_game", { id: g.id });
      toast(`${g.name} removed.`);
    }
  } catch (e) {
    toast(String(e), true);
  }
}

let toastT;
function toast(msg, err) {
  const t = $("#toast");
  t.textContent = msg;
  t.className = "on" + (err ? " err" : "");
  clearTimeout(toastT);
  toastT = setTimeout(() => (t.className = ""), 3400);
}

// --------------------------------------------------------------- scanner

/// Launchers first, then their records: shown one launcher at a time.
async function scanFlow(first) {
  const ov = $("#scanner"), done = $("#scan-done");
  const ids = ORDER.filter((id) => id !== "custom");
  $("#scan-title").textContent = first ? "Digging through your crates" : "Re-digging the crates";
  $("#scan-sub").textContent = "Looking for game launchers on this PC…";
  $("#scan-list").innerHTML = ids
    .map((id) => `<li class="looking" data-id="${id}" style="--lc:${LAUNCHERS[id].color}"><i></i><b>${id === "other" ? "Other installed games" : LAUNCHERS[id].name}</b><span></span></li>`)
    .join("");
  $("#scan-sum").textContent = "";
  done.disabled = true;
  done.textContent = "Shelve them";
  ov.hidden = false;
  const before = new Set(S.games.map((g) => g.id));
  $("#rescan").classList.add("busy");
  let s;
  try {
    [s] = await Promise.all([invoke("snapshot", { rescan: !first }), wait(400)]);
  } catch (e) {
    ov.hidden = true;
    return toast(String(e), true);
  } finally {
    $("#rescan").classList.remove("busy");
  }
  apply(s);
  const installed = new Set(s.launchers.map((l) => l.id));
  for (const id of ids) {
    await wait(first ? 150 : 80);
    const li = $(`#scan-list li[data-id="${id}"]`);
    const mine = s.games.filter((g) => g.launcher === id), n = mine.filter((g) => !sealed(g)).length;
    const wrapped = mine.filter((g) => sealed(g) && !g.pass).length, onPass = mine.filter((g) => sealed(g) && g.pass).length;
    const found = installed.has(id) || mine.length > 0;
    li.className = found ? "found" : "missing";
    const what = n ? `${n} record${n === 1 ? "" : "s"}` : "installed, no games";
    li.querySelector("span").textContent = found ? what + (wrapped ? ` · ${wrapped} sealed` : "") + (onPass ? ` · ${onPass} on Game Pass` : "") : "not here";
    if (found) sound.flip();
  }
  const total = s.games.filter(onShelf).length, hidden = s.games.filter((g) => !sealed(g)).length - total;
  const fresh = first ? 0 : s.games.filter((g) => !before.has(g.id)).length;
  const wrappedAll = s.games.filter((g) => sealed(g) && !g.pass).length, passAll = s.games.filter((g) => sealed(g) && g.pass).length;
  $("#scan-sum").innerHTML = `<b>${installed.size}</b> launchers · <b>${total}</b> records${wrappedAll ? ` · ${wrappedAll} sealed` : ""}${passAll ? ` · ${passAll} on Game Pass` : ""}${hidden ? ` · ${hidden} B-side${hidden === 1 ? "" : "s"}` : ""}${fresh ? ` · <b>${fresh} new</b>` : ""}`;
  $("#scan-sub").textContent = "Every game got a sleeve and a spot in its launcher's crate.";
  done.textContent = `Shelve ${total} record${total === 1 ? "" : "s"}`;
  done.disabled = false;
  done.focus();
}

$("#scan-done").onclick = () => {
  $("#scanner").hidden = true;
  if (!prefs.intro) (prefs.intro = true), savePrefs();
};

// ------------------------------------------------------------ add dialog

const dlg = $("#add-dlg");
let programs = null, draftGame = null;

async function openAdd(draft) {
  if (!dlg.open) dlg.showModal();
  $("#settings").hidden = true;
  if (draft) return showDraft(draft);
  $("#add-pick").hidden = false;
  $("#draft").hidden = true;
  try {
    programs = programs || (await invoke("programs"));
  } catch {
    programs = [];
  }
  renderPrograms();
}

function renderPrograms() {
  const q = $("#prog-q").value.trim().toLowerCase();
  const known = new Set(S.games.map((g) => g.id.replace(/^custom:/, "prog:")));
  const v = programs.filter((p) => !known.has(p.id) && p.name.toLowerCase().includes(q));
  const ul = $("#prog-list");
  ul.innerHTML = v.length
    ? v.map((p) => `<li><button data-id="${esc(p.id)}"><img alt="" src="${artUrl("icon", p.id)}"><b>${esc(p.name)}</b><em>File it ›</em></button></li>`).join("")
    : `<li class="none">${q ? "Nothing matches." : "Everything installed is already filed."}</li>`;
  for (const i of $$("img", ul)) i.onerror = () => (i.style.visibility = "hidden");
}

function showDraft(g) {
  draftGame = g;
  $("#add-pick").hidden = true;
  $("#draft").hidden = false;
  $("#draft-name").value = g.name;
  $("#draft-target").textContent = g.target + (g.args ? " " + g.args : "");
  renderDraftSleeve();
  $("#draft-name").focus();
  $("#draft-name").select();
}

function renderDraftSleeve() {
  const box = $("#draft-sleeve");
  box.innerHTML = "";
  box.append(sleeve({ ...draftGame, name: $("#draft-name").value.trim() || "Untitled", id: draftGame.id || "draft:" + draftGame.target }));
}

async function fromPath(path) {
  try {
    openAdd(await invoke("inspect_path", { path }));
  } catch (e) {
    toast(String(e), true);
  }
}

$("#draft").onsubmit = async (e) => {
  e.preventDefault();
  const name = $("#draft-name").value.trim();
  try {
    const id = await invoke("add_game", { game: { ...draftGame, name } });
    dlg.close();
    programs = null;
    S.shelf = "all";
    S.q = $("#q").value = "";
    await load();
    setFocus(id, false);
    toast(`Pressed “${name}” and filed it under ${LAUNCHERS.custom.name}.`);
  } catch (err) {
    toast(String(err), true);
  }
};
$("#draft-name").oninput = renderDraftSleeve;
$("#draft-back").onclick = () => openAdd();
$("#add-x").onclick = () => dlg.close();
$("#prog-q").oninput = renderPrograms;
$("#prog-list").onclick = (e) => {
  const b = e.target.closest("button[data-id]");
  const p = b && programs.find((x) => x.id === b.dataset.id);
  if (p) showDraft(p);
};
$("#browse").onclick = async () => {
  try {
    const g = await invoke("pick_file");
    if (g) showDraft(g);
  } catch (e) {
    toast(String(e), true);
  }
};
dlg.addEventListener("click", (e) => e.target === dlg && dlg.close());

// ------------------------------------------------------------------ input

$("#rail").addEventListener("click", (e) => {
  const open = e.target.closest("[data-open]");
  if (open) return invoke("open_launcher", { id: open.dataset.open }).catch((err) => toast(String(err), true));
  if (e.target.closest("#now")) {
    S.shelf = "all";
    S.q = $("#q").value = "";
    render();
    return setFocus(S.playing && S.playing.id, false);
  }
  const b = e.target.closest("[data-shelf]");
  if (b && b.dataset.shelf !== S.shelf) {
    S.shelf = b.dataset.shelf;
    render();
  }
});

$("#empty").addEventListener("click", (e) => {
  const b = e.target.closest("button");
  if (!b) return;
  if (b.dataset.open) invoke("open_launcher", { id: b.dataset.open }).catch((err) => toast(String(err), true));
  if (b.dataset.do === "clear") (S.q = $("#q").value = ""), render();
  if (b.dataset.do === "add") openAdd();
});

$("#q").addEventListener("input", (e) => {
  S.q = e.target.value;
  render();
});

$("#view").onclick = (e) => {
  const b = e.target.closest("button");
  if (b && b.dataset.v !== prefs.view) {
    prefs.view = b.dataset.v;
    savePrefs();
    render();
  }
};
$("#sort").onclick = () => {
  const keys = Object.keys(SORTS);
  prefs.sort = keys[(keys.indexOf(prefs.sort) + 1) % keys.length];
  savePrefs();
  render();
};
$("#rescan").onclick = () => scanFlow(false);
$("#play").onclick = () => play();
$("#d-actions").onclick = (e) => {
  const b = e.target.closest("[data-act]"), g = focused();
  if (b && g) act(b.dataset.act, g);
};
$("#d-status").onclick = (e) => {
  const b = e.target.closest("[data-goto]");
  if (!b) return;
  if (!S.list.some((g) => g.id === b.dataset.goto)) (S.shelf = "all"), (S.q = $("#q").value = ""), render();
  setFocus(b.dataset.goto, false);
};
$("#add").onclick = () => openAdd();
$("#mini-btn").onclick = () => invoke("show", { label: "mini", game: null }).then(() => load());

const W = T.window.getCurrentWindow();
$("#w-min").onclick = () => W.minimize();
$("#w-max").onclick = () => W.toggleMaximize();
$("#w-close").onclick = () => W.close();

// Settings popover.
$("#settings-btn").onclick = (e) => {
  e.stopPropagation();
  const pop = $("#settings");
  pop.hidden = !pop.hidden;
  $("#s-sound").checked = prefs.sound;
  $("#s-auto").checked = S.autostart;
  const n = S.games.filter(onShelf).length;
  $("#s-startmenu").innerHTML = `${ICONS.shortcut}Put all ${n} records in the Start menu`;
};
$("#s-rescan").innerHTML = `${ICONS.rescan}Rescan launchers`;
document.addEventListener("click", (e) => {
  if (!e.target.closest("#settings")) $("#settings").hidden = true;
});
$("#s-sound").onchange = (e) => {
  prefs.sound = sound.enabled = e.target.checked;
  savePrefs();
};
$("#s-auto").onchange = async (e) => {
  try {
    S.autostart = await invoke("set_autostart", { on: e.target.checked });
  } catch (err) {
    toast(String(err), true);
  }
  e.target.checked = S.autostart;
};
$("#s-startmenu").onclick = async () => {
  const ids = S.games.filter(onShelf).map((g) => g.id);
  try {
    const made = await invoke("shortcuts", { ids, place: "Programs" });
    toast(`${made.length} shortcuts in Start ▸ Platter.`);
  } catch (e) {
    toast(String(e), true);
  }
};
$("#s-rescan").onclick = () => {
  $("#settings").hidden = true;
  scanFlow(false);
};

// The crate: scroll, drag or arrow keys flip; click picks; click again plays.
const crate = $("#crate");
let wheelAcc = 0, wheelT = 0;
crate.addEventListener(
  "wheel",
  (e) => {
    e.preventDefault();
    wheelAcc += e.deltaY;
    const t = performance.now();
    if (Math.abs(wheelAcc) >= 40 && t - wheelT > 60) {
      step(Math.sign(wheelAcc));
      wheelAcc = 0;
      wheelT = t;
    }
  },
  { passive: false }
);
let drag = null, lastClick = { id: null, t: 0 };
crate.addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  const slot = e.target.closest(".slot");
  drag = { y: e.clientY, moved: false, id: slot && slot.dataset.id };
  crate.setPointerCapture(e.pointerId);
});
crate.addEventListener("pointermove", (e) => {
  if (!drag) return;
  const dy = e.clientY - drag.y;
  if (Math.abs(dy) > 6) (drag.moved = true), crate.classList.add("dragging");
  if (Math.abs(dy) >= 46) {
    step(dy > 0 ? 1 : -1);
    drag.y = e.clientY;
  }
});
crate.addEventListener("pointerup", () => {
  crate.classList.remove("dragging");
  const d = drag;
  drag = null;
  if (!d || d.moved || !d.id) return;
  const t = performance.now();
  if (d.id !== S.focus) setFocus(d.id);
  else if (lastClick.id === d.id && t - lastClick.t < 420) play();
  else {
    const s = slots.get(d.id);
    if (s) (s.classList.remove("pulse"), void s.offsetWidth, s.classList.add("pulse"));
  }
  lastClick = { id: d.id, t };
});

$("#wall").addEventListener("click", (e) => {
  const c = e.target.closest(".card");
  if (c) setFocus(c.dataset.id, false);
});
$("#wall").addEventListener("dblclick", (e) => {
  const c = e.target.closest(".card");
  if (c) play(S.list.find((g) => g.id === c.dataset.id));
});

document.addEventListener("keydown", (e) => {
  if (dlg.open || !$("#scanner").hidden) return;
  const typing = document.activeElement && document.activeElement.matches("input");
  const q = $("#q");
  if (e.key === "Escape") {
    $("#settings").hidden = true;
    if (typing) q.blur();
    if (S.q) (S.q = q.value = ""), render();
    return;
  }
  if ((e.ctrlKey && e.key.toLowerCase() === "f") || (e.key === "/" && !typing)) return e.preventDefault(), q.focus(), q.select();
  if (e.ctrlKey && e.key.toLowerCase() === "d") {
    e.preventDefault();
    const g = focused();
    if (g) act("fav", g);
    return;
  }
  if (e.key === "Enter") return e.preventDefault(), play();
  if (typing && !["ArrowUp", "ArrowDown", "PageUp", "PageDown"].includes(e.key)) return;
  const cols = prefs.view === "wall" ? getComputedStyle($("#wall")).gridTemplateColumns.split(" ").length : 1;
  const moves = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -cols, ArrowDown: cols, PageUp: -6, PageDown: 6, Home: -1e6, End: 1e6 };
  if (e.key in moves) return e.preventDefault(), step(moves[e.key]);
  if (e.key === " ") return e.preventDefault(), play();
  // Typing anywhere digs.
  if (e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey) q.focus();
});

// Files dropped anywhere on the window become a new record.
listen("tauri://drag-enter", () => ($("#drop-hint").hidden = false));
listen("tauri://drag-leave", () => ($("#drop-hint").hidden = true));
listen("tauri://drag-drop", (p) => {
  $("#drop-hint").hidden = true;
  if (p && p.paths && p.paths[0]) fromPath(p.paths[0]);
});

// Messages from background work (Store downloads finishing, failing).
listen("notice", (n) => toast(n.text, n.err));

let changedT;
listen("changed", () => {
  clearTimeout(changedT);
  changedT = setTimeout(() => load().catch(() => {}), 80);
});
listen("playing", (p) => {
  S.playing = p;
  if (p && S.pending && S.pending.id === p.id) S.pending = null;
  document.body.classList.toggle("spinning", !!p);
  renderRail();
  renderFocus();
});
listen("focus-game", (id) => {
  if (!S.list.some((g) => g.id === id)) (S.shelf = "all"), (S.q = $("#q").value = ""), render();
  setFocus(id, false);
});

setInterval(() => {
  if (!S.playing) return;
  renderNow();
  const g = focused();
  if (g && S.playing.id === g.id) deckLive(g);
}, 1000);

// Static labels.
$(".dig-i").innerHTML = ICONS.search;
$("#rescan").innerHTML = ICONS.rescan;
$("#add").innerHTML = `${ICONS.plus}Add a record`;
$("#mini-btn").innerHTML = `${ICONS.mini}Mini deck`;
$("#settings-btn").innerHTML = ICONS.gear;
$("#add-x").innerHTML = ICONS.close;

(async () => {
  try {
    const s = await invoke("snapshot", { rescan: false });
    apply(s);
    if (!S.lib.prefs.intro) scanFlow(true);
  } catch (e) {
    toast(String(e), true);
  }
})();
