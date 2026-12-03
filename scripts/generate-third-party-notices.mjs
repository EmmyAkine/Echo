import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const outputDirectory = path.join(root, "crates", "desktop-gui", "resources", "licence");
const frontendDirectory = path.join(root, "crates", "desktop-gui", "frontend");
const androidReportDirectory = process.env.ECHO_ANDROID_LICENSE_REPORT_DIR
  ? path.resolve(process.env.ECHO_ANDROID_LICENSE_REPORT_DIR)
  : path.join(root, "android-release", "app", "build", "reports", "dependency-license");
const generatedAt = new Date().toISOString();

function escapeHtml(value) {
  return String(value)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

function hashText(value) {
  return crypto.createHash("sha256").update(value).digest("hex");
}

function readText(filePath) {
  return fs.readFileSync(filePath, "utf8").replaceAll("\r\n", "\n").trim();
}

function findLicenseFiles(directory) {
  if (!fs.existsSync(directory)) return [];
  return fs.readdirSync(directory, { withFileTypes: true })
    .filter((entry) => entry.isFile() && /^(licen[cs]e|copying|notice|third[-_. ]party)([-_. ].*)?$/i.test(entry.name))
    .map((entry) => path.join(directory, entry.name))
    .sort();
}

function command(commandName, args, cwd) {
  const result = spawnSync(commandName, args, {
    cwd,
    encoding: "utf8",
    maxBuffer: 32 * 1024 * 1024,
    stdio: ["ignore", "pipe", "pipe"],
  });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(`${commandName} ${args.join(" ")} failed:\n${result.stderr || result.stdout}`);
  }
  return result.stdout;
}

function renderDocument(title, intro, body) {
  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${escapeHtml(title)}</title>
  <style>
    :root { color-scheme: light dark; }
    body { margin: 0; padding: 32px; background: #17191d; color: #e8ece9; font: 15px/1.55 system-ui, sans-serif; }
    main { max-width: 1080px; margin: 0 auto; }
    h1 { margin-top: 0; font-size: 30px; }
    h2 { margin-top: 36px; padding-top: 18px; border-top: 1px solid #3b4148; font-size: 21px; }
    h3 { margin-top: 26px; font-size: 17px; }
    a { color: #63dca2; }
    table { width: 100%; border-collapse: collapse; }
    th, td { padding: 9px 10px; border: 1px solid #3b4148; text-align: left; vertical-align: top; }
    th { background: #24282e; }
    pre { overflow-x: auto; white-space: pre-wrap; padding: 16px; border: 1px solid #3b4148; border-radius: 8px; background: #0f1114; }
    details { margin: 12px 0; }
    summary { cursor: pointer; font-weight: 650; }
    .muted { color: #aeb8b1; }
    @media (prefers-color-scheme: light) {
      body { background: #fff; color: #18231d; }
      h2 { border-color: #c8d4cc; }
      th, td { border-color: #c8d4cc; }
      th { background: #eff5f1; }
      pre { border-color: #c8d4cc; background: #f4f8f5; }
      .muted { color: #536259; }
    }
  </style>
</head>
<body><main><h1>${escapeHtml(title)}</h1><p class="muted">${escapeHtml(intro)}</p>${body}</main></body>
</html>
`;
}

function collectFrontend() {
  const lockPath = path.join(frontendDirectory, "package-lock.json");
  const lock = JSON.parse(fs.readFileSync(lockPath, "utf8"));
  const packages = Object.entries(lock.packages)
    .filter(([packageKey, metadata]) => packageKey.startsWith("node_modules/") && metadata.dev !== true)
    .map(([packageKey, metadata]) => {
      const packageDirectory = path.join(frontendDirectory, packageKey);
      const licenseFiles = findLicenseFiles(packageDirectory);
      const texts = licenseFiles.map((filePath) => ({ name: path.basename(filePath), text: readText(filePath) })).filter(({ text }) => text);
      return {
        name: packageKey.slice("node_modules/".length),
        version: metadata.version ?? "unknown",
        license: metadata.license ?? "Unknown",
        resolved: metadata.resolved ?? "",
        texts,
      };
    })
    .sort((left, right) => left.name.localeCompare(right.name));
  const licenseTexts = new Map();
  for (const packageInfo of packages) {
    for (const license of packageInfo.texts) {
      const id = hashText(license.text);
      if (!licenseTexts.has(id)) licenseTexts.set(id, { ...license, id, packages: [] });
      licenseTexts.get(id).packages.push(`${packageInfo.name} ${packageInfo.version}`);
    }
  }
  const rows = packages.map((packageInfo) => `<tr><td>${escapeHtml(packageInfo.name)}</td><td>${escapeHtml(packageInfo.version)}</td><td>${escapeHtml(packageInfo.license)}</td><td>${packageInfo.resolved ? `<a href="${escapeHtml(packageInfo.resolved)}">source</a>` : ""}</td></tr>`).join("\n");
  const texts = [...licenseTexts.values()].sort((left, right) => left.name.localeCompare(right.name)).map((license) => `<details><summary>${escapeHtml(license.name)} (${license.packages.length} package${license.packages.length === 1 ? "" : "s"})</summary><p class="muted">${escapeHtml(license.packages.join(", "))}</p><pre>${escapeHtml(license.text)}</pre></details>`).join("\n");
  const body = `<h2>Runtime package inventory (${packages.length})</h2><table><thead><tr><th>Package</th><th>Version</th><th>Declared licence</th><th>Source</th></tr></thead><tbody>${rows}</tbody></table><h2>License files</h2>${texts || "<p>No package license files were found in node_modules.</p>"}`;
  return { count: packages.length, html: renderDocument("Echo desktop frontend notices", "Generated from crates/desktop-gui/frontend/package-lock.json and the installed runtime package files.", body) };
}

function collectRust() {
  const template = path.join(root, "scripts", "cargo-about.hbs");
  const outputPath = path.join(outputDirectory, "rust-licenses.html");
  command("cargo", ["about", "generate", "-o", outputPath, template], root);
  return { path: outputPath, html: readText(outputPath) };
}

function collectAndroid() {
  const reportPath = path.join(androidReportDirectory, "echo-android.json");
  if (!fs.existsSync(reportPath)) {
    throw new Error(`Android license report is missing: ${reportPath}`);
  }
  const report = JSON.parse(fs.readFileSync(reportPath, "utf8"));
  const dependencies = report.dependencies ?? [];
  const rows = dependencies.map((dependency) => {
    const license = dependency.moduleLicense ?? "Unknown";
    const licenseUrl = dependency.moduleLicenseUrl;
    const licenseCell = licenseUrl ? `<a href="${escapeHtml(licenseUrl)}">${escapeHtml(license)}</a>` : escapeHtml(license);
    return `<tr><td>${escapeHtml(dependency.moduleName ?? "unknown")}</td><td>${escapeHtml(dependency.moduleVersion ?? "unknown")}</td><td>${licenseCell}</td><td>${dependency.moduleUrl ? `<a href="${escapeHtml(dependency.moduleUrl)}">source</a>` : ""}</td></tr>`;
  }).join("\n");
  const body = `<h2>Android release runtime inventory (${dependencies.length})</h2><p>License names, project links, and license URLs are taken from the resolved Android release dependency graph. The original generated report is also installed beside this page.</p><table><thead><tr><th>Module</th><th>Version</th><th>License</th><th>Source</th></tr></thead><tbody>${rows}</tbody></table>`;
  const html = renderDocument("Echo Android notices", "Generated from the Android releaseRuntimeClasspath dependency graph.", body);
  const outputPath = path.join(outputDirectory, "android-licenses.html");
  fs.writeFileSync(outputPath, html, "utf8");
  fs.copyFileSync(reportPath, path.join(outputDirectory, "android-licenses.json"));
  return { count: dependencies.length, path: outputPath };
}

function writeIndex(frontend, rust, android) {
  const body = `<h2>What this file contains</h2><p>This archive was generated for the Echo release from the exact Rust, desktop frontend, and Android release dependency graphs. Packages remain listed individually; repeated license text is kept in the relevant component report.</p><ul><li><a href="rust-licenses.html">Rust workspace notices</a></li><li><a href="frontend-licenses.html">Desktop frontend notices (${frontend.count} runtime packages)</a></li><li><a href="android-licenses.html">Android release notices (${android.count} runtime modules)</a></li></ul><p class="muted">Generated at ${escapeHtml(generatedAt)}.</p>`;
  const index = renderDocument("Echo third-party notices", "Generated open-source attribution archive for Echo.", body);
  fs.writeFileSync(path.join(outputDirectory, "THIRD_PARTY_NOTICES.html"), index, "utf8");
  fs.writeFileSync(path.join(outputDirectory, "THIRD_PARTY_NOTICES.md"), `# Echo third-party notices\n\nGenerated at ${generatedAt}.\n\n- [Rust workspace notices](rust-licenses.html)\n- [Desktop frontend notices](frontend-licenses.html)\n- [Android release notices](android-licenses.html)\n`, "utf8");
}

fs.mkdirSync(outputDirectory, { recursive: true });
for (const name of ["THIRD_PARTY_NOTICES.html", "THIRD_PARTY_NOTICES.md", "frontend-licenses.html", "rust-licenses.html", "android-licenses.html", "android-licenses.json"]) {
  const filePath = path.join(outputDirectory, name);
  if (fs.existsSync(filePath)) fs.rmSync(filePath);
}

const frontend = collectFrontend();
fs.writeFileSync(path.join(outputDirectory, "frontend-licenses.html"), frontend.html, "utf8");
const rust = collectRust();
const android = collectAndroid();
writeIndex(frontend, rust, android);
console.log(`Generated third-party notices in ${outputDirectory}`);
