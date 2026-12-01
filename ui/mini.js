// The mini player: one record at a time from your rotation (favourites and
// recently played first), spinning while its game runs.
const $ = (s) => document.querySelector(s);
const nowSecs = () => Math.floor(Date.now() / 1000);
let games = [], lib = makeLib({}), playing = null, queue = [], cur = null, browsedAt = 0, pending = null;
let disc = null, tt = null;

function buildQueue() {
  const vis = games.filter((g) => !lib.isHidden(g) && g.state !== "sealed");
  const rot = vis.filter((g) => lib.fav.has(g.id) || lib.stat(g.id).last > 0).sort((a, b) => lib.stat(b.id).last - lib.stat(a.id).last);
  const rest = vis.filter((g) => !rot.includes(g)).sort((a, b) => a.name.localeCompare(b.name));
  queue = [...rot, ...rest];
}

async function load() {
  const s = await invoke("snapshot", { rescan: false });
  games = s.games;
  lib = makeLib(s.lib);
  sound.enabled = lib.prefs.sound;
  setPlaying(s.playing);
  buildQueue();
  if (!cur || !queue.some((g) => g.id === cur)) cur = (playing && playing.id) || localStorage.getItem("mini-id") || (queue[0] && queue[0].id);
  if (!queue.some((g) => g.id === cur)) cur = queue[0] && queue[0].id;
  render();
}

function setPlaying(p) {
  playing = p;
  if (p && pending === p.id) pending = null;
  // A game starting takes the deck, unless you were just browsing.
  if (p && Date.now() - browsedAt > 8000) cur = p.id;
}

function render(dir) {
  const g = queue.find((x) => x.id === cur);
  $("#empty").hidden = !!g;
  for (const id of ["#prev", "#play", "#next", "#open"]) $(id).disabled = !g;
  if (!g) return;
  localStorage.setItem("mini-id", g.id);
  const L = launcherOf(g), media = $(".media");
  if (media.dataset.id !== g.id) {
    media.dataset.id = g.id;
    if (disc) disc.remove();
    disc = vinyl(g);
    media.prepend(disc);
    tt = turntable(disc.querySelector(".disc"));
    $("#sleeve").innerHTML = "";
    $("#sleeve").append(sleeve(g));
    const url = ambientUrl(g);
    $(".bg").style.backgroundImage = url ? `url("${url}")` : "none";
    if (!url) tintOf(g).then(([h, s]) => ($(".bg").style.backgroundImage = `radial-gradient(circle at 30% 50%, hsl(${h} ${s}% 45%), transparent 70%)`));
    $("#eyebrow").innerHTML = `<i style="--lc:${L.color}"></i>${esc(L.name)} · ${esc(catalog(g))}`;
    $("#title").textContent = g.name;
    $("#title").title = g.name;
    if (dir) {
      media.classList.remove("swap-n", "swap-p");
      void media.offsetWidth;
      media.classList.add(dir > 0 ? "swap-n" : "swap-p");
    }
  }
  const on = !!playing && playing.id === g.id, cue = !on && pending === g.id;
  $("#card").classList.toggle("spinning", on || cue);
  tt.spin(on || cue);
  const play = $("#play");
  play.classList.toggle("on", on || cue);
  play.innerHTML = on || cue ? '<span class="eq"><i></i><i></i><i></i></span>' : ICONS.play;
  play.title = on ? "Spinning" : "Drop the needle";
  live();
}

function live() {
  const g = queue.find((x) => x.id === cur);
  if (!g) return;
  const st = lib.stat(g.id), status = $("#status");
  if (playing && playing.id === g.id) status.innerHTML = `<b>Now spinning</b> ${clock(Math.max(0, nowSecs() - playing.since))}`;
  else if (pending === g.id) status.textContent = "Cueing up…";
  else if (playing) {
    const p = games.find((x) => x.id === playing.id);
    status.textContent = p ? `Spinning: ${p.name}` : "";
  } else if (g.state) status.textContent = stateWord(g);
  else status.textContent = st.last ? `Last spun ${ago(st.last)} · ${fmtDuration(st.secs)}` : "Never spun";
}

function move(n) {
  if (!queue.length) return;
  const i = queue.findIndex((g) => g.id === cur);
  cur = queue[(i + n + queue.length) % queue.length].id;
  browsedAt = Date.now();
  sound.flip();
  render(n);
}

async function play() {
  const g = queue.find((x) => x.id === cur);
  if (!g) return;
  if (playing && playing.id === g.id) return invoke("show", { label: "main", game: g.id });
  pending = g.id;
  sound.needle();
  render();
  try {
    await invoke("launch", { id: g.id });
  } catch {
    pending = null;
    render();
  }
  setTimeout(() => {
    if (pending === g.id) (pending = null), render();
  }, 90000);
}

$("#prev").innerHTML = ICONS.prev;
$("#next").innerHTML = ICONS.next;
$("#open").innerHTML = ICONS.expand;
$("#prev").onclick = () => move(-1);
$("#next").onclick = () => move(1);
$("#play").onclick = play;
$("#open").onclick = () => invoke("show", { label: "main", game: cur });
$("#sleeve").onclick = () => invoke("show", { label: "main", game: cur });

const card = $("#card"), menu = $("#menu");
// The whole card drags the widget around; buttons stay buttons.
card.addEventListener("mousedown", (e) => {
  if (e.button === 0 && !e.target.closest("button")) T.window.getCurrentWindow().startDragging();
});
card.addEventListener("wheel", (e) => move(e.deltaY > 0 ? 1 : -1), { passive: true });
card.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  menu.hidden = false;
  const r = card.getBoundingClientRect();
  menu.style.left = Math.min(e.clientX - r.left, r.width - 160) + "px";
  menu.style.top = Math.min(e.clientY - r.top, r.height - 80) + "px";
});
document.addEventListener("click", (e) => {
  if (!e.target.closest("#menu")) menu.hidden = true;
});
menu.onclick = (e) => {
  const a = e.target.closest("[data-a]");
  menu.hidden = true;
  if (!a) return;
  if (a.dataset.a === "open") invoke("show", { label: "main", game: cur });
  else invoke("close_mini");
};

let changedT;
listen("changed", () => {
  clearTimeout(changedT);
  changedT = setTimeout(() => load().catch(() => {}), 120);
});
listen("playing", (p) => {
  setPlaying(p);
  render();
});
setInterval(live, 1000);
load();
