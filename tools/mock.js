// A fake Platter backend for tools/preview.mjs: window.__TAURI__ over a
// scan dump, with the library kept in localStorage. mock.play(id) / mock.stop().
(() => {
  const scan = window.MOCK_SCAN;
  const now = () => Math.floor(Date.now() / 1000);
  const fresh = () => ({
    custom: [],
    stats: {
      "steam:322170": { secs: 26100, last: now() - 3 * 3600, plays: 31 },
      "riot:Riot Game valorant.live": { secs: 198000, last: now() - 86400, plays: 140 },
      "epic:Fortnite": { secs: 91000, last: now() - 4 * 86400, plays: 60 },
      "xbox:Microsoft.ForteBaseGame": { secs: 14400, last: now() - 9 * 86400, plays: 6 },
    },
    fav: ["riot:Riot Game valorant.live", "xbox:Microsoft.ForteBaseGame"],
    hidden: [],
    unhidden: [],
    prefs: null,
    mini: { open: false },
  });
  let lib = JSON.parse(localStorage.getItem("mocklib") || "null") || fresh();
  const save = () => localStorage.setItem("mocklib", JSON.stringify(lib));
  let playing = null;
  const handlers = {};
  const emit = (ev, payload) => (handlers[ev] || []).forEach((f) => f({ payload }));
  const games = () => [...scan.games, ...lib.custom];
  const changed = () => (save(), emit("changed"));
  const toggle = (arr, id, on) => (on ? (arr.includes(id) ? arr : [...arr, id]) : arr.filter((x) => x !== id));
  const draft = (p) => ({ id: "", name: p.split(/[\\/]/).pop().replace(/\.\w+$/, ""), launcher: "custom", target: p, args: "", dir: null, exe: p, art: {}, tint: null, tool: false });

  const cmds = {
    snapshot: () => ({ launchers: scan.launchers, games: games(), lib: structuredClone(lib), playing, autostart: false }),
    programs: () => scan.programs,
    open_updates: () => {},
    store_update: () => {},
    launch: ({ id }) => {
      const g = games().find((x) => x.id === id);
      if (g?.state === "sealed") {
        // Xbox: pretend the Store starts downloading it.
        if (g.store_id) setTimeout(() => ((g.state = "installing"), (g.progress = [3.1e9, 18.6e9]), changed()), 800);
        return;
      }
      const s = (lib.stats[id] ||= { secs: 0, last: 0, plays: 0 });
      s.plays++;
      s.last = now();
      changed();
      setTimeout(() => window.mock.play(id), 2500);
    },
    set_flag: ({ id, flag, on }) => {
      if (flag === "fav") lib.fav = toggle(lib.fav, id, on);
      else (lib.hidden = toggle(lib.hidden, id, on)), (lib.unhidden = toggle(lib.unhidden, id, !on));
      changed();
    },
    add_game: ({ game }) => {
      game.id = game.id && game.id.startsWith("custom:") ? game.id : "custom:" + (game.id.replace(/^prog:/, "") || now());
      game.launcher = "custom";
      lib.custom = [...lib.custom.filter((g) => g.id !== game.id), game];
      changed();
      return game.id;
    },
    remove_game: ({ id }) => ((lib.custom = lib.custom.filter((g) => g.id !== id)), changed()),
    inspect_path: ({ path }) => draft(path),
    pick_file: () => draft("D:\\Games\\Hollow Knight\\hollow_knight.exe"),
    reveal: () => {},
    shortcuts: ({ ids }) => ids.map((i) => i + ".lnk"),
    open_launcher: () => {},
    set_prefs: ({ prefs }) => ((lib.prefs = prefs), save()),
    set_autostart: ({ on }) => on,
    // ?accent=ff7a6b in the preview URL tries another wallpaper colour
    rice_theme: () => {
      const a = new URLSearchParams(location.search).get("accent") || "ed9582";
      const n = parseInt(a, 16);
      return `:root { --accent: #${a}; --accent-rgb: ${n >> 16}, ${(n >> 8) & 255}, ${n & 255}; --on-accent: #0a0a0a; --glass-a: 0.55; }`;
    },
    show: ({ label }) => {
      if (label === "mini") (lib.mini.open = true), changed();
    },
    close_mini: () => ((lib.mini.open = false), changed()),
  };
  const win = { minimize() {}, toggleMaximize() {}, close() {}, startDragging() {}, hide() {} };
  window.__TAURI__ = {
    core: {
      invoke: async (c, a) => {
        if (!cmds[c]) throw `mock: no command ${c}`;
        return structuredClone(cmds[c](a || {}) ?? null);
      },
    },
    event: { listen: async (ev, fn) => ((handlers[ev] ||= []).push(fn), () => {}) },
    window: { getCurrentWindow: () => win },
  };
  window.mock = {
    emit,
    play(id, ago = 0) {
      playing = { id, since: now() - ago };
      emit("playing", playing);
      emit("changed");
    },
    stop() {
      playing = null;
      emit("playing", null);
      emit("changed");
    },
    reset() {
      lib = fresh();
      save();
      location.reload();
    },
  };
})();
