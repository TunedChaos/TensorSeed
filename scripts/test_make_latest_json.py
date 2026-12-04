# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright 2026 Tuned Chaos
"""Tests for scripts/make-latest-json.

Run: python3 -m unittest discover -s scripts -p 'test_*.py'

The fixtures are empty installers with hand written signature files, so the
checks that need no key run everywhere. The --verify tests make a throwaway
minisign key and need the minisign command; they are skipped without it.
"""

import base64
import json
import pathlib
import shutil
import subprocess
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parent / "make-latest-json"
VER = "0.4.2"
NAMES = {
    "appimage": f"Tensorseed Desktop_{VER}_amd64.AppImage",
    "nsis": f"Tensorseed Desktop_{VER}_x64-setup.exe",
    "msi": f"Tensorseed Desktop_{VER}_x64_en-US.msi",
    "nsis_arm64": f"Tensorseed Desktop_{VER}_arm64-setup.exe",
    "msi_arm64": f"Tensorseed Desktop_{VER}_arm64_en-US.msi",
}
KEYS = {
    "appimage": "linux-x86_64-appimage",
    "nsis": "windows-x86_64-nsis",
    "msi": "windows-x86_64-msi",
    "nsis_arm64": "windows-aarch64-nsis",
    "msi_arm64": "windows-aarch64-msi",
}


def fake_sig(file_name, version=VER):
    """A Tauri style signature: base64 of a minisign signature file."""
    text = (
        "untrusted comment: signature from tauri secret key\n"
        + base64.b64encode(b"x" * 74).decode() + "\n"
        + f"trusted comment: timestamp:1\tfile:{file_name}\tversion:{version}\n"
        + base64.b64encode(b"y" * 64).decode() + "\n"
    )
    return base64.b64encode(text.encode()).decode()


class Tmp(unittest.TestCase):
    def setUp(self):
        self._d = tempfile.TemporaryDirectory()
        self.dir = pathlib.Path(self._d.name)
        self.addCleanup(self._d.cleanup)

    def installer(self, key, name=None, sig_for=None, version=VER, sign=True):
        name = name or NAMES[key]
        p = self.dir / name
        p.write_bytes(b"installer " + key.encode())
        if sign:
            pathlib.Path(str(p) + ".sig").write_text(fake_sig(sig_for or name, version))
        return p

    def run_script(self, *args):
        out = self.dir / "latest.json"
        r = subprocess.run(
            ["python3", str(SCRIPT), "--version", VER, "--notes", "n", "--out", str(out), *args],
            capture_output=True, text=True)
        return r, out

    def flags(self, keys, **kw):
        a = []
        for k in keys:
            a += ["--" + k.replace("_", "-"), str(self.installer(k, **kw))]
        return a


class Feed(Tmp):
    def test_all_five_keys_with_urls_and_signatures(self):
        r, out = self.run_script(*self.flags(KEYS))
        self.assertEqual(r.returncode, 0, r.stderr)
        doc = json.loads(out.read_text())
        self.assertEqual(sorted(doc["platforms"]), sorted(KEYS.values()))
        self.assertEqual(doc["version"], VER)
        for k, v in KEYS.items():
            p = doc["platforms"][v]
            self.assertEqual(p["signature"], fake_sig(NAMES[k]))
            # A space in a file name becomes a period, as on GitHub.
            self.assertEqual(
                p["url"],
                "https://github.com/TunedChaos/TensorSeed/releases/download/v"
                + VER + "/" + NAMES[k].replace(" ", "."))

    def test_the_arm64_pair_is_optional_but_all_or_nothing(self):
        r, out = self.run_script(*self.flags(["appimage", "nsis", "msi"]))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(
            sorted(json.loads(out.read_text())["platforms"]),
            ["linux-x86_64-appimage", "windows-x86_64-msi", "windows-x86_64-nsis"])
        for only in ("nsis_arm64", "msi_arm64"):
            r, _ = self.run_script(*self.flags(["nsis", "msi", only]))
            self.assertNotEqual(r.returncode, 0)
            self.assertIn("both --nsis-arm64 and --msi-arm64", r.stderr)

    def test_arm64_alone_is_enough_for_a_feed(self):
        r, out = self.run_script(*self.flags(["nsis_arm64", "msi_arm64"]))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(
            sorted(json.loads(out.read_text())["platforms"]),
            ["windows-aarch64-msi", "windows-aarch64-nsis"])

    def test_nothing_given_is_an_error(self):
        r, _ = self.run_script()
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("at least one", r.stderr)


class Refusals(Tmp):
    def refused(self, args, text):
        r, out = self.run_script(*args)
        self.assertNotEqual(r.returncode, 0, "should have been refused")
        self.assertIn(text, r.stderr)
        self.assertFalse(out.exists())

    def test_missing_signature(self):
        a = self.flags(["nsis", "msi"]) + [
            "--nsis-arm64", str(self.installer("nsis_arm64", sign=False)),
            "--msi-arm64", str(self.installer("msi_arm64"))]
        self.refused(a, ".sig is missing")

    def test_signature_for_another_version(self):
        a = self.flags(["nsis", "msi", "msi_arm64"]) + [
            "--nsis-arm64", str(self.installer("nsis_arm64", version="0.4.1"))]
        self.refused(a, "was signed for version '0.4.1'")

    def test_signature_made_for_another_file(self):
        a = self.flags(["nsis", "msi", "msi_arm64"]) + [
            "--nsis-arm64", str(self.installer("nsis_arm64", sig_for="other-setup.exe"))]
        self.refused(a, "was made for 'other-setup.exe'")

    def test_an_x64_installer_given_as_arm64_is_refused(self):
        # Its own signature is valid for its own name, so only the
        # architecture in the file name can catch it.
        x64_nsis = self.installer("nsis")
        x64_msi = self.installer("msi")
        self.refused(
            ["--nsis", str(x64_nsis), "--msi", str(x64_msi),
             "--nsis-arm64", str(x64_nsis), "--msi-arm64", str(x64_msi)],
            "is not an ARM64 installer")

    def test_an_arm64_installer_given_as_x64_is_refused(self):
        self.refused(
            ["--nsis", str(self.installer("nsis_arm64")), "--msi", str(self.installer("msi_arm64"))],
            "is an ARM64 installer")


@unittest.skipUnless(shutil.which("minisign"), "needs the minisign command")
class Verify(Tmp):
    def keypair(self):
        sec, pub = self.dir / "k.key", self.dir / "k.pub"
        subprocess.run(["minisign", "-G", "-W", "-f", "-s", str(sec), "-p", str(pub)],
                       check=True, capture_output=True)
        return sec, pub

    def sign(self, sec, path, version=VER):
        # Tauri's signature is base64 of the whole minisign signature file.
        sig = self.dir / "tmp.minisig"
        subprocess.run(
            ["minisign", "-S", "-s", str(sec), "-m", str(path), "-x", str(sig),
             "-t", f"timestamp:1\tfile:{path.name}\tversion:{version}"],
            check=True, capture_output=True)
        pathlib.Path(str(path) + ".sig").write_text(base64.b64encode(sig.read_bytes()).decode())

    def test_every_signature_is_checked_including_arm64(self):
        sec, pub = self.keypair()
        paths = {}
        for k in KEYS:
            p = self.installer(k, sign=False)
            self.sign(sec, p)
            paths[k] = p
        args = []
        for k, p in paths.items():
            args += ["--" + k.replace("_", "-"), str(p)]
        r, out = self.run_script(*args, "--verify", "--pubkey", str(pub))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(len(json.loads(out.read_text())["platforms"]), 5)
        # Change one ARM64 byte after signing: refused.
        paths["msi_arm64"].write_bytes(b"tampered")
        r, _ = self.run_script(*args, "--verify", "--pubkey", str(pub))
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("signature does not verify", r.stderr)

    def test_a_signature_from_another_key_is_refused(self):
        sec, pub = self.keypair()
        other = self.dir / "o.key"
        subprocess.run(["minisign", "-G", "-W", "-f", "-s", str(other), "-p", str(self.dir / "o.pub")],
                       check=True, capture_output=True)
        args = []
        for k in KEYS:
            p = self.installer(k, sign=False)
            self.sign(other if k == "nsis_arm64" else sec, p)
            args += ["--" + k.replace("_", "-"), str(p)]
        r, _ = self.run_script(*args, "--verify", "--pubkey", str(pub))
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("arm64-setup.exe", r.stderr)


if __name__ == "__main__":
    unittest.main()
