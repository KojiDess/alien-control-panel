// Build, sign and publish a release that installed copies will offer as an update.
//   npm run release            (uses release-notes/<version>.md, else the commit list)
// Needs: gh signed in, the signing key (default ~/.tauri/alien-control-panel.key,
// or TAURI_SIGNING_PRIVATE_KEY), a clean working tree, and a version bump in
// src-tauri/tauri.conf.json, src-tauri/Cargo.toml and package.json.
import { execFileSync, execSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const REPO = "KojiDess/alien-control-panel";
const sh = (cmd, opts = {}) => execSync(cmd, { stdio: "inherit", shell: true, ...opts });
const out = (cmd) => execSync(cmd, { encoding: "utf8", shell: true }).trim();
const fail = (msg) => { console.error(`\n${msg}`); process.exit(1); };

const conf = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8"));
const version = conf.version;
const tag = `v${version}`;
const pkg = JSON.parse(readFileSync("package.json", "utf8"));
const cargo = readFileSync("src-tauri/Cargo.toml", "utf8").match(/^version = "(.+)"/m)?.[1];
if (pkg.version !== version || cargo !== version) fail(`Versions differ: tauri.conf ${version}, package.json ${pkg.version}, Cargo.toml ${cargo}`);
if (out("git status --porcelain")) fail("Commit your changes first, the release is built from main as pushed");
if (out(`git tag -l ${tag}`) || out(`gh release list --repo ${REPO} --json tagName --jq ".[].tagName"`).split("\n").includes(tag))
  fail(`${tag} already exists. Bump the version first`);

const key = process.env.TAURI_SIGNING_PRIVATE_KEY ?? join(homedir(), ".tauri", "alien-control-panel.key");
if (!process.env.TAURI_SIGNING_PRIVATE_KEY && !existsSync(key)) fail(`Signing key not found at ${key}`);
const env = { ...process.env, TAURI_SIGNING_PRIVATE_KEY: key, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? "" };

sh("git push origin main");
sh("npm run tauri build", { env });

const target = process.env.CARGO_TARGET_DIR ?? "src-tauri/target";
const built = join(target, "release", "bundle", "nsis", `${conf.productName}_${version}_x64-setup.exe`);
if (!existsSync(built) || !existsSync(`${built}.sig`)) fail(`Build output missing: ${built}(.sig)`);

mkdirSync("dist-release", { recursive: true });
const asset = `AlienControlPanel_${version}_x64-setup.exe`;
copyFileSync(built, join("dist-release", asset));
copyFileSync(`${built}.sig`, join("dist-release", `${asset}.sig`));

const notesFile = join("release-notes", `${version}.md`);
let notes;
if (existsSync(notesFile)) notes = readFileSync(notesFile, "utf8").trim();
else {
  const last = out(`gh release list --repo ${REPO} --limit 1 --json tagName --jq ".[0].tagName"`);
  notes = out(`git log --format="- %s" ${last ? `${last}..HEAD` : "HEAD"}`);
}
writeFileSync(join("dist-release", "notes.md"), notes + "\n");

writeFileSync(join("dist-release", "latest.json"), JSON.stringify({
  version,
  notes,
  pub_date: new Date().toISOString(),
  platforms: {
    "windows-x86_64": {
      signature: readFileSync(`${built}.sig`, "utf8").trim(),
      url: `https://github.com/${REPO}/releases/download/${tag}/${asset}`,
    },
  },
}, null, 2));

execFileSync("gh", [
  "release", "create", tag, "--repo", REPO, "--target", "main", "--title", `Alien Control Panel ${version}`,
  "--notes-file", join("dist-release", "notes.md"),
  join("dist-release", asset), join("dist-release", `${asset}.sig`), join("dist-release", "latest.json"),
], { stdio: "inherit" });
console.log(`\nPublished ${tag}. Installed copies will offer it within 6 hours, or at next launch.`);
