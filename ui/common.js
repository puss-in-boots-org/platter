// Shared by the main window and the mini player: the backend API, launcher
// labels, sleeves, vinyl, play stats and sounds.
const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const listen = (ev, fn) => T.event.listen(ev, (e) => fn(e.payload));

// The rice hub's shared theme (~/.config/rice/theme.css: accent from the wallpaper,
// glass). Put before common.css so Platter's own tokens win wherever names clash
// (--bg, --text, --line…); only --accent*, --on-accent and --glass-a come from it.
(() => {
  const st = document.createElement("style");
  st.id = "rice-theme";
  document.head.prepend(st);
  const pull = () => invoke("rice_theme").then((css) => { if (css !== st.textContent) st.textContent = css; }, () => {});
  pull();
  setInterval(pull, 3000);
})();

const ART = window.ART_BASE || "http://art.localhost";
const artUrl = (kind, id) => `${ART}/${kind}/${encodeURIComponent(id)}`;

const LAUNCHERS = {
  steam: { name: "Steam", code: "STM", color: "#66c0f4" },
  epic: { name: "Epic Games", code: "EPC", color: "#e6e0d4" },
  xbox: { name: "Xbox", code: "XBX", color: "#62c42a" },
  ea: { name: "EA app", code: "EAX", color: "#ff5252" },
  ubisoft: { name: "Ubisoft Connect", code: "UBI", color: "#4f8bff" },
  battlenet: { name: "Battle.net", code: "BNT", color: "#25a8ff" },
  riot: { name: "Riot Client", code: "RIO", color: "#ff4655" },
  gog: { name: "GOG Galaxy", code: "GOG", color: "#b46cf6" },
  rockstar: { name: "Rockstar Games", code: "RSG", color: "#fcb51c" },
  amazon: { name: "Amazon Games", code: "AMZ", color: "#ff9d1a" },
  other: { name: "Loose records", code: "LSE", color: "#b3aaa0" },
  custom: { name: "Own pressings", code: "OWN", color: "#f47eb8" },
};
const launcherOf = (g) => LAUNCHERS[g.launcher] || LAUNCHERS.other;

const el = (tag, cls, html) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (html != null) e.innerHTML = html;
  return e;
};
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

function hash(s) {
  let h = 2166136261;
  for (const c of s) h = Math.imul(h ^ c.codePointAt(0), 16777619);
  return h >>> 0;
}

/// "STM 322170": Steam's app id, else four digits from the id.
function catalog(g) {
  const num = g.launcher === "steam" ? g.id.split(":")[1] : String(hash(g.id) % 10000).padStart(4, "0");
  return `${launcherOf(g).code} ${num}`;
}

// ------------------------------------------------------------- library

function makeLib(lib) {
  const fav = new Set(lib.fav || []), hidden = new Set(lib.hidden || []), unhidden = new Set(lib.unhidden || []);
  return {
    raw: lib,
    fav,
    isHidden: (g) => hidden.has(g.id) || (g.tool && !unhidden.has(g.id)),
    stat: (id) => (lib.stats && lib.stats[id]) || { secs: 0, last: 0, plays: 0 },
    prefs: Object.assign({ view: "crate", sort: "az", sound: true, intro: false }, lib.prefs || {}),
  };
}

/// Download state: sealed (not installed), cutting (an install or update is
/// downloading or waiting), moving (bytes have started arriving), p = 0..1.
function pressing(g) {
  const [done, total] = g.progress || [0, 0];
  const p = total ? Math.min(1, done / total) : 0;
  const sealed = g.state === "sealed";
  const moving = !sealed && total > 0 && done > 0 && done < total;
  return { sealed, cutting: g.state === "installing" || moving, moving, p, done, total };
}

/// A word for the record's download state, or "".
function stateWord(g) {
  if (g.state === "sealed") return g.pass ? "Game Pass" : "Sealed";
  const { p, total, moving } = pressing(g);
  if (g.state === "installing") return total ? `Pressing ${Math.floor(p * 100)}%` : "Pressing";
  if (g.state === "update") return moving ? `Update ${Math.floor(p * 100)}%` : "Update waiting";
  return "";
}

function fmtBytes(b) {
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (b >= 1000 && i < u.length - 1) (b /= 1000), i++;
  return `${b < 10 && i ? b.toFixed(1) : Math.round(b)} ${u[i]}`;
}

function fmtDuration(secs) {
  if (!secs) return "none yet";
  const h = Math.floor(secs / 3600), m = Math.floor((secs % 3600) / 60);
  if (h) return `${h}h ${String(m).padStart(2, "0")}m`;
  return m ? `${m}m` : "under a minute";
}
const clock = (secs) => {
  const h = Math.floor(secs / 3600), m = Math.floor((secs % 3600) / 60), s = secs % 60;
  return `${h ? h + ":" : ""}${String(m).padStart(h ? 2 : 1, "0")}:${String(s).padStart(2, "0")}`;
};
function ago(unix) {
  if (!unix) return "never";
  const d = Date.now() / 1000 - unix;
  if (d < 90) return "just now";
  if (d < 3600) return `${Math.round(d / 60)} min ago`;
  if (d < 86400) return `${Math.round(d / 3600)} h ago`;
  if (d < 86400 * 2) return "yesterday";
  if (d < 86400 * 30) return `${Math.round(d / 86400)} days ago`;
  return new Date(unix * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" });
}

// ------------------------------------------------------------- colour

/// The game's colour as [hue, saturation%]: Xbox's tint, else the icon's
/// most colourful pixels, else a hue from its id. Cached per game.
const tints = new Map();
function tintOf(g) {
  if (tints.has(g.id)) return tints.get(g.id);
  const fallback = [hash(g.id) % 360, 55];
  let p;
  const hex = g.tint && /^#([0-9a-f]{6})$/i.exec(g.tint);
  if (hex) p = Promise.resolve(rgbToHs(...[0, 2, 4].map((i) => parseInt(hex[1].slice(i, i + 2), 16))));
  else if (!g.art || !(g.art.icon || g.exe)) p = Promise.resolve(fallback);
  else {
    p = new Promise((res) => {
      const img = new Image();
      img.crossOrigin = "anonymous";
      img.onload = () => {
        try {
          const c = document.createElement("canvas");
          c.width = c.height = 24;
          const x = c.getContext("2d", { willReadFrequently: true });
          x.drawImage(img, 0, 0, 24, 24);
          const d = x.getImageData(0, 0, 24, 24).data;
          let best = null, r = 0, gg = 0, b = 0, w = 0;
          for (let i = 0; i < d.length; i += 4) {
            if (d[i + 3] < 128) continue;
            const mx = Math.max(d[i], d[i + 1], d[i + 2]), mn = Math.min(d[i], d[i + 1], d[i + 2]);
            const sat = mx ? (mx - mn) / mx : 0, wt = sat * sat * (mx / 255) + 0.01;
            r += d[i] * wt; gg += d[i + 1] * wt; b += d[i + 2] * wt; w += wt;
          }
          if (w > 0.5) best = rgbToHs(r / w, gg / w, b / w);
          res(best || fallback);
        } catch { res(fallback); }
      };
      img.onerror = () => res(fallback);
      img.src = artUrl("icon", g.id);
    });
  }
  tints.set(g.id, p);
  return p;
}
function rgbToHs(r, g, b) {
  r /= 255; g /= 255; b /= 255;
  const mx = Math.max(r, g, b), mn = Math.min(r, g, b), d = mx - mn;
  let h = 0;
  if (d) h = mx === r ? ((g - b) / d) % 6 : mx === g ? (b - r) / d + 2 : (r - g) / d + 4;
  const l = (mx + mn) / 2, s = d ? d / (1 - Math.abs(2 * l - 1)) : 0;
  return [Math.round((h * 60 + 360) % 360), Math.round(Math.min(78, Math.max(28, s * 100)))];
}
function applyTint(node, g) {
  const [h, s] = [hash(g.id) % 360, 55];
  node.style.setProperty("--h", h);
  node.style.setProperty("--s", s + "%");
  tintOf(g).then(([h2, s2]) => {
    node.style.setProperty("--h", h2);
    node.style.setProperty("--s", s2 + "%");
  });
}

// ------------------------------------------------------------- sleeves

const DESIGNS = ["swiss", "rings", "split", "dots"];

/// A square record sleeve: the launcher's art when it has some, else a
/// generated design in the game's colour.
function sleeve(g) {
  const a = g.art || {};
  const s = el("div", "sleeve");
  s.style.setProperty("--lc", launcherOf(g).color);
  applyTint(s, g);
  const tag = `<span class="tag"><i></i>${esc(g.name)}</span>`;
  const img = (cls, kind, src) => {
    const i = el("img", cls);
    i.draggable = false;
    i.decoding = "async";
    // A wall of 600 Game Pass sleeves only fetches what scrolls into view.
    i.loading = "lazy";
    i.onerror = () => i.remove();
    i.src = src || artUrl(kind, g.id);
    return i;
  };
  if (a.cover && g.launcher === "xbox") {
    if (g.tint) s.style.background = g.tint;
    s.classList.add("tinted");
    s.append(img("art", "cover"));
  } else if (a.hero) {
    s.append(img("art", "hero"));
    if (a.logo) s.append(img("logo", "logo"));
    // Xbox splash screens carry the title already.
    else if (g.launcher !== "xbox") {
      s.append(el("div", "shade"));
      const t = el("div", "t", esc(g.name));
      Object.assign(t.style, { left: "7%", right: "7%", bottom: "7%", fontSize: titleSize(g.name) * 0.5 + "cqw" });
      s.append(t);
    }
  } else if (a.cover) {
    s.append(img("art", "cover"));
  } else if (a.web_cover) {
    // Store box art for Xbox games that aren't installed.
    s.append(img("art", "cover", a.web_cover));
  } else {
    const d = DESIGNS[hash(g.id) % DESIGNS.length];
    s.classList.add("gen", "d-" + d);
    s.style.setProperty("--fs", titleSize(g.name) + "cqw");
    s.innerHTML = `<div class="t">${esc(g.name)}</div><div class="cat">${esc(catalog(g))}</div>${d === "swiss" ? '<div class="rule"></div>' : ""}`;
    if (a.icon || g.exe) s.append(img("ico", "icon"));
  }
  s.insertAdjacentHTML("beforeend", tag);
  // Shrink-wrap and a sticker for sealed records; a sticker and a meter for new pressings.
  const p = pressing(g);
  if (p.sealed) {
    s.classList.add("sealed");
    s.insertAdjacentHTML("beforeend", `<span class="wrap"></span>${g.pass ? '<span class="seal pass">Game Pass</span>' : '<span class="seal">Sealed</span>'}`);
  } else if (g.state) {
    s.insertAdjacentHTML("beforeend", `<span class="seal new">${g.state === "installing" ? "Pressing" : "New pressing"}</span>`);
    if (p.total) s.insertAdjacentHTML("beforeend", `<span class="meter"><i style="width:${(p.p * 100).toFixed(1)}%"></i></span>`);
  }
  return s;
}

/// Font size (cqw) that fits a title on a generated sleeve.
function titleSize(name) {
  const words = name.split(/\s+/);
  const longest = Math.max(...words.map((w) => w.length));
  return Math.min(30, 148 / Math.max(longest * 0.98, Math.sqrt(name.length) * 2.3));
}

/// A record: grooves, the game's art on the label, a fixed sheen.
function vinyl(g) {
  const v = el("div", "vinyl", '<div class="disc"><div class="label"></div></div><div class="sheen"></div>');
  if (g) setLabel(v, g);
  return v;
}
function setLabel(v, g) {
  const label = v.querySelector(".label");
  applyTint(label, g);
  const a = g.art || {};
  label.innerHTML = "";
  const kind = a.cover && g.launcher !== "xbox" ? "cover" : a.hero ? "hero" : a.web_cover ? "web" : a.icon || g.exe ? "icon" : null;
  if (!kind) return;
  const i = el("img", kind === "icon" ? "ico" : "");
  i.draggable = false;
  i.onerror = () => i.remove();
  i.src = kind === "web" ? a.web_cover : artUrl(kind, g.id);
  label.append(i);
}

/// The best wide picture for the room light behind everything.
function ambientUrl(g) {
  const a = g.art || {};
  if (a.hero) return artUrl("hero", g.id);
  if (a.cover) return artUrl("cover", g.id);
  if (a.web_hero || a.web_cover) return a.web_hero || a.web_cover;
  if (a.icon || g.exe) return artUrl("icon", g.id);
  return null;
}

/// Spin a record up and down like a real platter (Web Animations).
function turntable(disc) {
  const anim = disc.animate([{ rotate: "0deg" }, { rotate: "360deg" }], { duration: 1800, iterations: Infinity });
  anim.playbackRate = 0;
  let target = 0, raf = 0;
  const tick = () => {
    const r = anim.playbackRate, next = r + (target - r) * 0.06;
    anim.playbackRate = Math.abs(next - target) < 0.004 ? target : next;
    raf = anim.playbackRate === target ? 0 : requestAnimationFrame(tick);
  };
  return {
    spin(on) {
      target = on ? 1 : 0;
      if (!raf) raf = requestAnimationFrame(tick);
    },
    get on() { return target === 1; },
  };
}

// --------------------------------------------------------------- sound

/// Needle drop and crate flips, made with Web Audio (no sound files).
const sound = (() => {
  let ctx;
  const ac = () => (ctx ||= new AudioContext());
  const noise = (secs) => {
    const c = ac(), b = c.createBuffer(1, Math.ceil(c.sampleRate * secs), c.sampleRate), d = b.getChannelData(0);
    for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;
    return b;
  };
  return {
    enabled: true,
    needle() {
      if (!this.enabled) return;
      const c = ac(), t = c.currentTime;
      // The thump of the stylus landing.
      const o = c.createOscillator(), og = c.createGain();
      o.frequency.setValueAtTime(90, t);
      o.frequency.exponentialRampToValueAtTime(38, t + 0.16);
      og.gain.setValueAtTime(0.0001, t);
      og.gain.exponentialRampToValueAtTime(0.5, t + 0.01);
      og.gain.exponentialRampToValueAtTime(0.0001, t + 0.22);
      o.connect(og).connect(c.destination);
      o.start(t); o.stop(t + 0.25);
      // Then a second of surface crackle.
      const len = 1.6, b = c.createBuffer(1, Math.ceil(c.sampleRate * len), c.sampleRate), d = b.getChannelData(0);
      for (let i = 0; i < d.length; i++) {
        const p = i / d.length;
        d[i] = (Math.random() < 0.0016 ? (Math.random() * 2 - 1) * 0.9 : (Math.random() * 2 - 1) * 0.035) * (1 - p);
      }
      const src = c.createBufferSource(), f = c.createBiquadFilter(), g = c.createGain();
      src.buffer = b;
      f.type = "bandpass"; f.frequency.value = 2600; f.Q.value = 0.7;
      g.gain.value = 0.55;
      src.connect(f).connect(g).connect(c.destination);
      src.start(t + 0.05);
    },
    flip() {
      if (!this.enabled) return;
      const c = ac(), t = c.currentTime, src = c.createBufferSource(), f = c.createBiquadFilter(), g = c.createGain();
      src.buffer = noise(0.05);
      f.type = "bandpass"; f.frequency.value = 1700 + Math.random() * 500; f.Q.value = 1.4;
      g.gain.setValueAtTime(0.09, t);
      g.gain.exponentialRampToValueAtTime(0.0001, t + 0.05);
      src.connect(f).connect(g).connect(c.destination);
      src.start(t);
    },
  };
})();

const ICONS = {
  search: '<svg class="i" viewBox="0 0 24 24"><circle cx="11" cy="11" r="6.5"/><path d="m20 20-4.2-4.2"/></svg>',
  play: '<svg class="i" viewBox="0 0 24 24"><path d="M8 5.5v13l11-6.5z" fill="currentColor" stroke="none"/></svg>',
  prev: '<svg class="i" viewBox="0 0 24 24"><path d="M18 6v12L9 12zM6 6v12" fill="currentColor"/></svg>',
  next: '<svg class="i" viewBox="0 0 24 24"><path d="M6 6v12l9-6zM18 6v12" fill="currentColor"/></svg>',
  star: '<svg class="i" viewBox="0 0 24 24"><path d="m12 3.5 2.6 5.4 5.9.8-4.3 4.1 1 5.8L12 16.9l-5.2 2.7 1-5.8-4.3-4.1 5.9-.8z"/></svg>',
  folder: '<svg class="i" viewBox="0 0 24 24"><path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/></svg>',
  shortcut: '<svg class="i" viewBox="0 0 24 24"><rect x="3.5" y="4" width="17" height="12" rx="2"/><path d="M8 20h8M12 16v4M10 9.5h4.5V14M14.5 9.5 9.5 14.5"/></svg>',
  bside: '<svg class="i" viewBox="0 0 24 24"><circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="2.2"/><path d="M5 19 19 5"/></svg>',
  unbside: '<svg class="i" viewBox="0 0 24 24"><circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="2.2"/></svg>',
  trash: '<svg class="i" viewBox="0 0 24 24"><path d="M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12"/></svg>',
  external: '<svg class="i" viewBox="0 0 24 24"><path d="M14 4h6v6M20 4l-9 9M18 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10"/></svg>',
  rescan: '<svg class="i" viewBox="0 0 24 24"><path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3M19.5 4.5v4h-4"/></svg>',
  plus: '<svg class="i" viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg>',
  gear: '<svg class="i" viewBox="0 0 24 24"><circle cx="12" cy="12" r="3"/><path d="M12 3v2.2M12 18.8V21M3 12h2.2M18.8 12H21M5.6 5.6l1.6 1.6M16.8 16.8l1.6 1.6M5.6 18.4l1.6-1.6M16.8 7.2l1.6-1.6"/></svg>',
  mini: '<svg class="i" viewBox="0 0 24 24"><rect x="3.5" y="5" width="17" height="14" rx="2.5"/><rect x="11.5" y="11.5" width="7" height="5.5" rx="1.2" fill="currentColor" stroke="none"/></svg>',
  expand: '<svg class="i" viewBox="0 0 24 24"><path d="M14 4h6v6M10 20H4v-6M20 4l-6.5 6.5M4 20l6.5-6.5"/></svg>',
  close: '<svg class="i" viewBox="0 0 24 24"><path d="M6 6l12 12M18 6 6 18"/></svg>',
  download: '<svg class="i" viewBox="0 0 24 24"><path d="M12 4v11M7 10.5l5 5 5-5M5 19.5h14"/></svg>',
};
