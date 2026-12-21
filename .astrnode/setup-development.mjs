import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { delimiter, join } from "node:path";

const windows = process.platform === "win32";

function run(command, args) {
  const result = spawnSync(command, args, { stdio: "inherit" });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(`${command} ${args.join(" ")} failed (${result.signal ?? result.status}).`);
  }
}

function check(command, args) {
  return spawnSync(command, args, { stdio: "ignore" }).status === 0;
}

function installSystemPackages() {
  if (process.platform !== "linux" || !check("apt-get", ["--version"])) return;

  const packages = [
    "build-essential",
    "ca-certificates",
    "curl",
    "pkg-config",
    "libdbus-1-dev",
    "libwebkit2gtk-4.1-dev",
    "libxdo-dev",
    "libssl-dev",
    "libayatana-appindicator3-dev",
    "librsvg2-dev",
    "python3-venv",
  ];
  const missing = packages.filter((name) => {
    const query = ["--show", "--showformat=${db:Status-Status}", name];
    return spawnSync("dpkg-query", query, { encoding: "utf8" }).stdout !== "installed";
  });
  if (missing.length === 0) return;

  const apt = process.getuid() === 0 ? ["env"] : ["sudo", "-n", "--", "env"];
  apt.push("DEBIAN_FRONTEND=noninteractive", "apt-get", "-o", "DPkg::Lock::Timeout=300");
  const [command, ...args] = apt;
  run(command, [...args, "update"]);
  run(command, [...args, "install", "--yes", "--no-install-recommends", "--no-remove", ...missing]);
}

function installRust() {
  if (check("cargo", ["--version"])) return;

  const cargoBin = join(process.env.CARGO_HOME || join(homedir(), ".cargo"), "bin");
  process.env.PATH = [cargoBin, process.env.PATH].filter(Boolean).join(delimiter);
  if (check("cargo", ["--version"])) return;
  if (check("rustup", ["--version"])) {
    run("rustup", ["default", "stable"]);
    return;
  }

  const installerDir = mkdtempSync(join(tmpdir(), "aftereffects-clip-importer-rustup-"));
  try {
    const arch = { x64: "x86_64", arm64: "aarch64", ia32: "i686" }[process.arch];
    if (windows && !arch) throw new Error(`Unsupported Rust host architecture ${process.arch}.`);
    const installer = join(installerDir, windows ? "rustup-init.exe" : "rustup-init.sh");
    const url = windows
      ? `https://static.rust-lang.org/rustup/dist/${arch}-pc-windows-msvc/rustup-init.exe`
      : "https://sh.rustup.rs";
    run("curl", [
      "--proto", "=https", "--tlsv1.2", "--fail", "--silent", "--show-error", "--location",
      "--output", installer, url,
    ]);
    const options = ["-y", "--profile", "minimal", "--default-toolchain", "stable"];
    if (windows) run(installer, options);
    else run("sh", [installer, ...options]);
  } finally {
    rmSync(installerDir, { recursive: true, force: true });
  }
}

try {
  installSystemPackages();
  installRust();
  run("cargo", ["build", "--locked", "--workspace"]);

  const usePythonLauncher = windows && check("py", ["-3", "--version"]);
  const python = usePythonLauncher ? "py" : windows ? "python" : "python3";
  const pythonArgs = usePythonLauncher ? ["-3"] : [];
  run(python, [...pythonArgs, "-m", "venv", ".venv"]);
  const venvPython = windows ? ".venv\\Scripts\\python.exe" : ".venv/bin/python";
  run(venvPython, ["-m", "pip", "install", "-r", "requirements.txt"]);
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
