// Builds the site's pages from the repository's own Markdown, so the docs
// are written once, in docs/, and read the same on GitHub and on the site.
import { cpSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const site = join(dirname(fileURLToPath(import.meta.url)), "..");
const repo = join(site, "..");
const out = join(site, "src/content/docs");
const github = "https://github.com/likeBloodMoon/pctools/blob/main";

// Page slug → source file. index.mdx and download.mdx are the site's own.
const pages = {
  pages: "docs/pages.md",
  diagnose: "docs/diagnose.md",
  storage: "docs/storage.md",
  cleanup: "docs/cleanup.md",
  network: "docs/network.md",
  tweaks: "docs/tweaks.md",
  repair: "docs/repair.md",
  software: "docs/software.md",
  history: "docs/history.md",
  technician: "docs/technician.md",
  "command-line": "docs/command-line.md",
  json: "docs/json.md",
  safety: "docs/safety.md",
  roadmap: "docs/roadmap.md",
  building: "docs/building.md",
  changelog: "CHANGELOG.md",
  releasing: "RELEASING.md",
  security: "SECURITY.md",
};
const slugOf = Object.fromEntries(Object.entries(pages).map(([slug, file]) => [file, slug]));

/** A link as written in `from`, pointed at the site's page for it. */
function link(target, from) {
  if (/^(https?:|mailto:|#)/.test(target)) return target;
  const [path, hash = ""] = target.split("#");
  const anchor = hash ? `#${hash}` : "";
  const file = join(dirname(from), path).replaceAll("\\", "/");
  if (file === "README.md") return `/${anchor}`;
  if (slugOf[file]) return `/${slugOf[file]}/${anchor}`;
  if (path.endsWith("/")) return `${github.replace("/blob/", "/tree/")}/${file}`;
  if (file.startsWith("docs/json")) return `/${file.slice(5)}${anchor}`;
  return `${github}/${file}${anchor}`;
}

function convert(text, from) {
  const title = text.match(/^# (.+)$/m)[1];
  let body = text
    .replace(/^# .+\n/m, "")
    .replace(/^\[← Back to the README\]\(\.\.\/README\.md\)\n/m, "")
    // GitHub's alerts as Starlight asides.
    .replace(/^> \[!(NOTE|TIP|WARNING|CAUTION|IMPORTANT)\]\n((?:>.*\n?)*)/gm, (_, kind, lines) => {
      const type = { NOTE: "note", TIP: "tip", WARNING: "caution", CAUTION: "danger", IMPORTANT: "note" }[kind];
      return `:::${type}\n${lines.replace(/^> ?/gm, "").trimEnd()}\n:::\n`;
    })
    .replace(/\]\(([^)\s]+)\)/g, (_, target) => `](${link(target, from)})`)
    // Screenshots go through Astro's image pipeline.
    .replace(/<img src="images\/([^"]+)" alt="([^"]*)"[^>]*>/g, "![$2](../../assets/screens/$1)")
    .trim();
  const lead = body.split("\n\n").find((p) => /^[A-Z`*]/.test(p) && !p.startsWith("!"));
  const description = (lead ?? title)
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/[*`]/g, "")
    .split(/(?<=\.)\s/)[0];
  return `---\ntitle: ${JSON.stringify(title)}\ndescription: ${JSON.stringify(description)}\neditUrl: ${github.replace("/blob/", "/edit/")}/${from}\n---\n\n${body}\n`;
}

for (const file of readdirSync(out)) {
  if (!file.endsWith(".mdx")) rmSync(join(out, file), { recursive: true, force: true });
}
for (const [slug, file] of Object.entries(pages)) {
  writeFileSync(join(out, `${slug}.md`), convert(readFileSync(join(repo, file), "utf8"), file));
}

// The version to download is the one the Scoop manifest points at, which
// is updated once a release is out. `next` is the version the docs already
// describe, while it isn't released yet.
const { version } = JSON.parse(readFileSync(join(repo, "packaging/scoop/pctools.json"), "utf8"));
const source = readFileSync(join(repo, "Cargo.toml"), "utf8").match(/^version = "(.+)"$/m)[1];
const next = source === version ? null : source;
mkdirSync(join(site, "src/generated"), { recursive: true });
writeFileSync(join(site, "src/generated/meta.json"), JSON.stringify({ version, next }) + "\n");

mkdirSync(join(site, "src/assets/screens"), { recursive: true });
cpSync(join(repo, "docs/images"), join(site, "src/assets/screens"), { recursive: true });
cpSync(join(repo, "docs/json"), join(site, "public/json"), { recursive: true });
cpSync(join(repo, "assets/pctools-256.png"), join(site, "public/pctools-256.png"));
console.log(`synced ${Object.keys(pages).length} pages, version ${version}`);
