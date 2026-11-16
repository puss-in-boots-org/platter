// Serves ui/ in a normal browser with a fake backend (tools/mock.js) built
// from a real scan dump, so the UI can be worked on without the app.
//   platter.exe --dump scan.json
//   node tools/preview.mjs scan.json [port]
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const ui = path.join(here, "..", "ui");
const scan = JSON.parse(fs.readFileSync(process.argv[2], "utf8"));
const port = Number(process.argv[3] || 5179);
const all = [...scan.games, ...scan.programs];
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".png": "image/png", ".jpg": "image/jpeg", ".svg": "image/svg+xml" };

http
  .createServer((req, res) => {
    const url = decodeURIComponent(req.url.split("?")[0]);
    if (url === "/mock.js") return send(res, path.join(here, "mock.js"));
    const art = /^\/art\/(\w+)\/(.+)$/.exec(url);
    if (art) {
      // Only real picture files: exe icons need the app.
      const g = all.find((x) => x.id === art[2]);
      const p = g && (g.art[art[1]] || (art[1] === "icon" ? g.exe : null));
      return p && /\.(png|jpe?g)$/i.test(p) ? send(res, p) : (res.writeHead(404), res.end());
    }
    const file = path.join(ui, url === "/" ? "index.html" : url);
    if (!file.startsWith(ui)) return res.writeHead(403), res.end();
    if (file.endsWith(".html") && fs.existsSync(file)) {
      const inject = `<script>window.ART_BASE="/art";window.MOCK_SCAN=${JSON.stringify(scan)}</script><script src="/mock.js"></script>\n<script src="common.js">`;
      res.writeHead(200, { "Content-Type": "text/html" });
      return res.end(fs.readFileSync(file, "utf8").replace('<script src="common.js">', inject));
    }
    send(res, file);
  })
  .listen(port, () => console.log(`preview on http://localhost:${port}`));

function send(res, file) {
  fs.readFile(file, (err, data) => {
    if (err) return res.writeHead(404), res.end();
    res.writeHead(200, { "Content-Type": types[path.extname(file).toLowerCase()] || "application/octet-stream", "Access-Control-Allow-Origin": "*" });
    res.end(data);
  });
}
