// Development APK for a standalone Exact game. Run from its Cargo workspace.
import {
  existsSync,
  readFileSync,
  mkdirSync,
  writeFileSync,
  copyFileSync,
  readdirSync,
} from "node:fs";
import { join, resolve, dirname } from "node:path";
import { homedir } from "node:os";
import { createHash } from "node:crypto";

export async function quest({
  id, title, library, performanceLog = false, run = false,
  vulkanManifest, examplePackage, cargoFeatures = [], defaultFeatures = true, scripted = false,
}) {
  const vulkan = vulkanManifest !== undefined;
  if (scripted && (run || !vulkan || examplePackage !== "exact-game-quest-vulkan" ||
      !/^dev\.exact\.vulkan\.script\.(upstream|direct)$/.test(id)))
    throw Error("Scripted motion requires an isolated Vulkan tracking probe");
  if (!/^[a-z][a-z0-9_.]+$/i.test(id) || !/^[a-z0-9_]+$/.test(library))
    throw Error("Invalid Android package or library");
  const win = process.platform === "win32";
  const sdk = process.env.ANDROID_HOME,
    ndk = process.env.ANDROID_NDK_HOME,
    jdk = process.env.JAVA_HOME;
  if (!sdk || !ndk || !jdk)
    throw Error("Set ANDROID_HOME, ANDROID_NDK_HOME and JAVA_HOME");
  const newest = (dir) => {
    const latest = readdirSync(dir)
      .filter((n) => /^[\d.]+$/.test(n.replace(/^android-/, "")))
      .sort((a, b) => a.localeCompare(b, "en", { numeric: true }))
      .at(-1);
    if (!latest) throw Error("Install an Android SDK version in " + dir);
    return join(dir, latest);
  };
  const tools = newest(join(sdk, "build-tools"));
  const android = join(newest(join(sdk, "platforms")), "android.jar");
  const java = (name) => join(jdk, "bin", name + (win ? ".exe" : ""));
  const tool = (name) => join(tools, name + (win ? ".exe" : ""));
  const out = resolve(vulkan ? "target/quest-vulkan" : "target/quest"),
    libs = join(out, "lib/arm64-v8a");
  mkdirSync(libs, { recursive: true });
  const env = { ...process.env, EXACT_VK_SCRIPTED: scripted ? "1" : "0" };
  // Only package a layer supplied for this invocation. Never inherit a
  // previous build's library from the reusable output directory.
  const validation = vulkan && process.env.EXACT_XR_VALIDATION_LAYER;
  env.EXACT_XR_VALIDATE = validation ? "1" : "0";
  const layer = "lib/arm64-v8a/libVkLayer_khronos_validation.so";
  if (validation) copyFileSync(resolve(validation), join(out, layer));
  const assets = join(out, "assets");
  if (vulkan) {
    const manifest = readFileSync(vulkanManifest);
    if (!manifest.length) throw Error("Expected a baked Vulkan manifest");
    mkdirSync(assets, { recursive: true });
    writeFileSync(join(assets, "shaders.vk"), manifest);
    env.EXACT_VULKAN_MANIFEST_SHA256 = createHash("sha256").update(manifest).digest("hex");
  }
  const call = (cmd, args, cwd = out) => {
    const p = Bun.spawnSync([cmd, ...args], {
      cwd,
      env,
      stdout: "inherit",
      stderr: "inherit",
    });
    if (p.exitCode !== 0) throw Error(cmd + " failed with " + p.exitCode);
  };
  const host = win
    ? "windows"
    : process.platform === "darwin"
      ? "darwin"
      : "linux";
  env.CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = join(
    ndk,
    "toolchains/llvm/prebuilt",
    host + "-x86_64",
    "bin",
    "aarch64-linux-android29-clang" + (win ? ".cmd" : ""),
  );
  call(
    "cargo",
    [
      "build",
      "--locked",
      "--target-dir",
      resolve("target"),
      "-j4",
      "--target",
      "aarch64-linux-android",
      ...(defaultFeatures ? [] : ["--no-default-features"]),
      ...(cargoFeatures.length ? ["--features", cargoFeatures.join(",")] : []),
      ...(examplePackage ? ["-p", examplePackage, "--example", library] : []),
    ],
    process.cwd(),
  );
  copyFileSync(
    resolve("target/aarch64-linux-android/debug", examplePackage ? "examples" : ".", "lib" + library + ".so"),
    join(libs, "libgame.so"),
  );
  const ver = "1.1.63",
    file = "openxr_loader_for_android-" + ver + ".aar";
  const cache = join(
    process.env.XDG_CACHE_HOME ?? join(homedir(), ".cache"),
    "exact/openxr-loader",
    ver,
    file,
  );
  const bytes = existsSync(cache)
    ? readFileSync(cache)
    : new Uint8Array(
        await (
          await fetch(
            "https://repo.maven.apache.org/maven2/org/khronos/openxr/openxr_loader_for_android/" +
              ver +
              "/" +
              file,
          )
        ).arrayBuffer(),
      );
  if (
    createHash("sha256").update(bytes).digest("hex") !==
    "622419d2f6741c3443a3beb4779af0764318edd01830de967f24c741ebcded73"
  )
    throw Error("OpenXR loader checksum mismatch");
  if (!existsSync(cache)) {
    mkdirSync(dirname(cache), { recursive: true });
    writeFileSync(cache, bytes);
  }
  writeFileSync(join(out, file), bytes);
  call(java("jar"), ["xf", file, "jni/arm64-v8a/libopenxr_loader.so"]);
  copyFileSync(
    join(out, "jni/arm64-v8a/libopenxr_loader.so"),
    join(libs, "libopenxr_loader.so"),
  );
  writeFileSync(
    join(out, "AndroidManifest.xml"),
    readFileSync(join(import.meta.dir, "AndroidManifest.xml"), "utf8")
      .replace("GAME_ID", id)
      .replace('android.hardware.vr.headtracking" android:required="true"', feature =>
        scripted ? feature.replace('"true"', '"false"') : feature)
      .replace('android:glEsVersion="0x00030000"', (gles) => vulkan
        ? 'android:name="android.hardware.vulkan.version" android:version="0x00401000"'
        : gles)
      .replace("PERFORMANCE_LOG", performanceLog ? "true" : "false")
      .replace(
        "GAME_TITLE",
        title
          .replaceAll("&", "&amp;")
          .replaceAll('"', "&quot;")
          .replaceAll("<", "&lt;"),
      ),
  );
  call(java("javac"), [
    "--release",
    "11",
    "-classpath",
    android,
    "-d",
    ".",
    join(import.meta.dir, "SessionActivity.java"),
    join(import.meta.dir, vulkan ? "vulkan" : ".", "QuestActivity.java"),
  ]);
  call(java("java"), [
    "-cp",
    join(tools, "lib/d8.jar"),
    "com.android.tools.r8.D8",
    "--min-api",
    "29",
    "--lib",
    android,
    "--output",
    ".",
    "dev/exact/quest/SessionActivity.class",
    "dev/exact/quest/QuestActivity.class",
  ]);
  call(tool("aapt2"), [
    "link",
    ...(vulkan ? ["-A", assets] : []),
    "-I",
    android,
    "--manifest",
    "AndroidManifest.xml",
    "-o",
    "unsigned.apk",
  ]);
  call(java("jar"), [
    "uf",
    "unsigned.apk",
    "classes.dex",
    "lib/arm64-v8a/libgame.so",
    "lib/arm64-v8a/libopenxr_loader.so",
    ...(validation ? [layer] : []),
  ]);
  call(tool("zipalign"), ["-f", "4", "unsigned.apk", "aligned.apk"]);
  const key = join(homedir(), ".android/debug.keystore");
  if (!existsSync(key)) throw Error("Create an Android debug keystore first");
  call(java("java"), [
    "-jar",
    join(tools, "lib/apksigner.jar"),
    "sign",
    "--ks",
    key,
    "--ks-pass",
    "pass:android",
    "--out",
    "game.apk",
    "aligned.apk",
  ]);
  if (scripted) {
    const info = Bun.spawnSync([tool("aapt"), "dump", "badging", join(out, "game.apk")]);
    const text = info.stdout.toString();
    if (info.exitCode !== 0 || !text.includes("package: name='" + id + "'") ||
        !text.includes("uses-feature-not-required: name='android.hardware.vr.headtracking'"))
      throw Error("Check the signed probe package and optional head tracking");
  }
  console.log(join(out, "game.apk"));
  if (run) {
    const adb = join(sdk, "platform-tools", win ? "adb.exe" : "adb");
    call(adb, ["install", "-r", "game.apk"]);
    call(adb, [
      "shell",
      "am",
      "start",
      "-S",
      "-n",
      id + "/dev.exact.quest.QuestActivity",
    ]);
  }
}
