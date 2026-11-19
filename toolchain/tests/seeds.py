"""Apply each seed to a scratch copy of the source, build it, and require its test to fail.

    python3 toolchain/tests/seeds.py SCRATCH [NAME...]

A seed is a patch in `seeds/` that removes one closing check. Its header names the test
that must then fail (in `Attacks` unless it names its class) and the text that failure must contain. The copy is
built once unpatched and every named test must pass there; then each patch is applied, the
copy built, the test run and the patch reversed. Every seed is tried; the exit is nonzero
if a test did not pass unpatched, or a seed did not apply, did not build, or was not
refused for its own reason.
"""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
SEEDS = Path(__file__).resolve().parent / "seeds"


def run(*argv, cwd=None, stdin=None):
    return subprocess.run([str(arg) for arg in argv], cwd=cwd, stdin=stdin, capture_output=True, text=True)


def header(patch, key):
    for line in patch.read_text().splitlines():
        if line.startswith(f"# {key}: "):
            return line.split(": ", 1)[1]
    return None


def main():
    scratch = Path(sys.argv[1]).resolve()
    wanted = sys.argv[2:]
    source = scratch / "src"
    source.mkdir(parents=True, exist_ok=True)
    # By content and without the source's times: a file that differs is new to the build.
    copied = run("rsync", "-rlpc", "--delete", "--exclude", "/target", "--exclude", "/.git", "--exclude", "/node_modules", f"{ROOT}/", f"{source}/")
    assert copied.returncode == 0, copied.stderr
    def profile(patch):
        selected = header(patch, "profile") or "debug"
        assert selected in ("debug", "release"), f"invalid profile for {patch.name}"
        return selected

    def build(selected):
        flags = ["--release"] if selected == "release" else []
        return run("cargo", "build", *flags, "--target-dir", scratch / "target", "-p", "exact-cli",
                   "-p", "exact-toolchain", "--bins", cwd=source)

    def test(name, selected):
        if name.startswith("cargo:"):
            _, target, test = name.split(":")
            flags = ["--release"] if selected == "release" else []
            result = run("cargo", "test", *flags, "--target-dir", scratch / "target", "-p", "exact-toolchain",
                         "--test", target, "--", "--exact", test, "--nocapture", cwd=source)
            assert "running 1 test" in result.stdout, result.stderr
            return result
        bins = scratch / "target" / selected
        return run(sys.executable, ROOT / "toolchain/tests/publish_test.py", bins, name if "." in name else f"Attacks.{name}")

    patches = [patch for patch in sorted(SEEDS.glob("*.patch"))
               if not wanted or any(name in patch.name for name in wanted)]
    assert patches, "no seed matches"
    rows, failed = [], False
    here = [patch for patch in patches
            if not (header(patch, "platform") and not sys.platform.startswith(header(patch, "platform")))]
    rows += [(patch.stem, f"skipped: needs {header(patch, 'platform')}") for patch in patches if patch not in here]
    for selected in sorted({profile(patch) for patch in here}):
        control = build(selected)
        assert control.returncode == 0, control.stderr[-2000:]
        for name in sorted({header(patch, "test") for patch in here if profile(patch) == selected}):
            clean = test(name, selected)
            ran = clean.returncode == 0 and "skipped" not in clean.stderr.splitlines()[-1]
            assert ran, f"{name} does not pass and run on the unpatched copy:\n{clean.stderr[-2000:]}"
    for patch in here:
        name, expect = header(patch, "test"), header(patch, "expect")
        with patch.open() as text:
            applied = run("patch", "-p1", "--no-backup-if-mismatch", cwd=source, stdin=text)
        if applied.returncode != 0:
            rows.append((patch.stem, "DID NOT APPLY: " + applied.stdout.strip().splitlines()[-1]))
            failed = True
        else:
            built = build(profile(patch))
            seeded = test(name, profile(patch)) if built.returncode == 0 else None
            output = (seeded.stdout + seeded.stderr) if seeded else ""
            reasons = [line for line in output.splitlines() if expect in line]
            reasons.sort(key=lambda line: not line.startswith("AssertionError"))
            reason = reasons[0] if reasons else ""
            if seeded is None:
                rows.append((patch.stem, "DID NOT BUILD: " + built.stderr.strip().splitlines()[-1]))
            elif seeded.returncode == 0:
                rows.append((patch.stem, f"NOT REFUSED: {name} passed"))
            elif not reason:
                rows.append((patch.stem, f"FAILED FOR ANOTHER REASON: {output.strip().splitlines()[-1]}"))
            else:
                rows.append((patch.stem, f"refused by {name}: {reason.strip()[:160]}"))
            failed |= not rows[-1][1].startswith("refused")
        with patch.open() as text:
            reversed_ = run("patch", "-R", "-p1", "--no-backup-if-mismatch", cwd=source, stdin=text)
        assert applied.returncode != 0 or reversed_.returncode == 0, reversed_.stdout
    for stem, result in rows:
        print(f"{stem}: {result}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
