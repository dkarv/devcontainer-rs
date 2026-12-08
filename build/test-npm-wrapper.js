const test = require("node:test");
const assert = require("node:assert/strict");

const {
  detectLibc,
  resolveBinaryPackage,
  resolveInstalledBinary,
} = require("../npm/launcher");
const runtimeConfig = require("../npm/runtime-config");

test("maps darwin x64 to the darwin x64 native package", () => {
  const resolved = resolveBinaryPackage({
    platform: "darwin",
    arch: "x64",
  });
  assert.equal(resolved.target, "darwin-x64");
  assert.equal(
    resolved.packageName,
    "@devcontainer-rs/devcontainer-darwin-x64",
  );
});

test("maps darwin arm64 to the darwin arm64 native package", () => {
  const resolved = resolveBinaryPackage({
    platform: "darwin",
    arch: "arm64",
  });
  assert.equal(resolved.target, "darwin-arm64");
  assert.equal(
    resolved.packageName,
    "@devcontainer-rs/devcontainer-darwin-arm64",
  );
});

test("maps linux x64 glibc to the gnu native package", () => {
  const resolved = resolveBinaryPackage({
    platform: "linux",
    arch: "x64",
    libc: "gnu",
  });
  assert.equal(resolved.target, "linux-x64-gnu");
  assert.equal(
    resolved.packageName,
    "@devcontainer-rs/devcontainer-linux-x64-gnu",
  );
});

test("maps linux x64 musl to the musl native package", () => {
  const resolved = resolveBinaryPackage({
    platform: "linux",
    arch: "x64",
    libc: "musl",
  });
  assert.equal(resolved.target, "linux-x64-musl");
  assert.equal(
    resolved.packageName,
    "@devcontainer-rs/devcontainer-linux-x64-musl",
  );
});

test("maps linux arm64 glibc to the arm64 gnu native package", () => {
  const resolved = resolveBinaryPackage({
    platform: "linux",
    arch: "arm64",
    libc: "gnu",
  });
  assert.equal(resolved.target, "linux-arm64-gnu");
  assert.equal(
    resolved.packageName,
    "@devcontainer-rs/devcontainer-linux-arm64-gnu",
  );
});

test("maps linux arm64 musl to the arm64 musl native package", () => {
  const resolved = resolveBinaryPackage({
    platform: "linux",
    arch: "arm64",
    libc: "musl",
  });
  assert.equal(resolved.target, "linux-arm64-musl");
  assert.equal(
    resolved.packageName,
    "@devcontainer-rs/devcontainer-linux-arm64-musl",
  );
});

test("detects musl when ldd reports on stderr and exits non-zero", () => {
  const detected = detectLibc({
    platform: "linux",
    env: {},
    report: {
      getReport() {
        return { header: {} };
      },
    },
    execFileSync(command, args) {
      if (command === "getconf" && args[0] === "GNU_LIBC_VERSION") {
        throw new Error("not glibc");
      }
      if (command === "ldd" && args[0] === "--version") {
        const error = new Error("musl ldd writes version to stderr");
        error.stderr = "musl libc (x86_64)\nVersion 1.2.5\n";
        throw error;
      }
      throw new Error(`unexpected command: ${command}`);
    },
  });

  assert.equal(detected, "musl");
});

test("maps win32 x64 to the windows x64 native package", () => {
  const resolved = resolveBinaryPackage({
    platform: "win32",
    arch: "x64",
  });
  assert.equal(resolved.target, "win32-x64");
  assert.equal(resolved.triple, "x86_64-pc-windows-msvc");
  assert.equal(
    resolved.packageName,
    "@devcontainer-rs/devcontainer-win32-x64",
  );
  assert.equal(resolved.binaryName, "devcontainer.exe");
});

test("rejects unsupported platforms with a helpful error", () => {
  for (const system of [
    { platform: "win32", arch: "arm64" },
    { platform: "freebsd", arch: "x64" },
  ]) {
    assert.throws(() => resolveBinaryPackage(system), /Unsupported platform/);
  }
});

test("resolves the windows native binary with its .exe name", () => {
  const fs = require("node:fs");
  const os = require("node:os");
  const path = require("node:path");
  const packageDir = fs.mkdtempSync(
    path.join(os.tmpdir(), "devcontainer-rs-win32-package-"),
  );
  fs.mkdirSync(path.join(packageDir, "bin"));
  fs.writeFileSync(path.join(packageDir, "package.json"), "{}");
  fs.writeFileSync(path.join(packageDir, "bin", "devcontainer.exe"), "");
  fs.chmodSync(path.join(packageDir, "bin", "devcontainer.exe"), 0o755);

  const resolved = resolveInstalledBinary({
    system: { platform: "win32", arch: "x64" },
    resolvePackageJson() {
      return path.join(packageDir, "package.json");
    },
  });

  assert.equal(
    resolved.binaryPath,
    path.join(packageDir, "bin", "devcontainer.exe"),
  );
});

test("fails cleanly when the expected native dependency is not installed", () => {
  assert.throws(
    () =>
      resolveInstalledBinary({
        packageRoot: process.cwd(),
        system: {
          platform: "darwin",
          arch: "arm64",
        },
        resolvePackageJson() {
          throw new Error("missing package");
        },
      }),
    /not installed/,
  );
});

test("runtime config optional dependency set matches supported targets", () => {
  const packageNames = Object.values(runtimeConfig.supportedTargets).map(
    (target) => target.packageName,
  );
  assert.deepEqual(packageNames.sort(), [
    "@devcontainer-rs/devcontainer-darwin-arm64",
    "@devcontainer-rs/devcontainer-darwin-x64",
    "@devcontainer-rs/devcontainer-linux-arm64-gnu",
    "@devcontainer-rs/devcontainer-linux-arm64-musl",
    "@devcontainer-rs/devcontainer-linux-x64-gnu",
    "@devcontainer-rs/devcontainer-linux-x64-musl",
    "@devcontainer-rs/devcontainer-win32-x64",
  ]);
});

test("every native target declares its packaged binary name", () => {
  for (const target of Object.values(runtimeConfig.supportedTargets)) {
    const expected = target.os === "win32" ? "devcontainer.exe" : "devcontainer";
    assert.equal(target.binaryName, expected, target.target);
    assert.equal(
      runtimeConfig.binaryRelativePath(target),
      `bin/${expected}`,
      target.target,
    );
  }
});
