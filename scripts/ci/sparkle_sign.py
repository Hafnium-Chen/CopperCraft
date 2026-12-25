"""Sign update packages and feeds as Sparkle's sign_update does, with OpenSSL, where that Mac tool cannot run.

  sparkle_sign.py check KEY PUBLIC   stop unless the public key belongs to the signing key
  sparkle_sign.py sign KEY FILE      print the signature of a package
  sparkle_sign.py feed KEY FEED      sign a feed in place

Every signature is checked before it is used. KEY is a file with the base64 seed that Sparkle keeps.
"""

import base64
from pathlib import Path
import re
import subprocess
import sys
import tempfile

SEED = bytes.fromhex("302e020100300506032b657004220420")  # what stands before an Ed25519 seed in a PKCS #8 key
WARNING = """<!-- sparkle-sign-warning:
IMPORTANT: This file was signed by Sparkle. Any modifications to this file requires re-signing this file \
with generate_appcast or sign_update! The signed signature will be embedded at the end of this file.
-->"""


def openssl(*args: object) -> bytes:
    return subprocess.run(["openssl", *map(str, args)], check=True, stdout=subprocess.PIPE).stdout


class Key:
    def __init__(self, file: Path, work: Path):
        seed = base64.b64decode(file.read_text().strip(), validate=True)
        if len(seed) != 32:
            sys.exit("the signing key must be a seed of 32 bytes")
        self.private, self.public, self.work = work / "private.der", work / "public.der", work
        self.private.touch(mode=0o600)
        self.private.write_bytes(SEED + seed)
        self.public.write_bytes(openssl("pkey", "-inform", "DER", "-in", self.private, "-pubout", "-outform", "DER"))

    def sign(self, file: Path) -> str:
        made = self.work / "signature"
        shared = ("-rawin", "-in", file, "-keyform", "DER")
        openssl("pkeyutl", "-sign", *shared, "-inkey", self.private, "-out", made)
        openssl("pkeyutl", "-verify", *shared, "-pubin", "-inkey", self.public, "-sigfile", made)
        return base64.b64encode(made.read_bytes()).decode()

    def sign_feed(self, feed: Path) -> None:
        text = feed.read_text(encoding="utf-8")
        if "sparkle-signatures:" in text:
            sys.exit(f"{feed} is signed already")
        body = re.sub(r"^<\?xml[^>]*\?>\s*", "", text).rstrip()
        signed = f'<?xml version="1.0" encoding="utf-8" standalone="yes"?>{WARNING}{body}'.encode()
        part = self.work / "feed"
        part.write_bytes(signed)
        end = f"<!-- sparkle-signatures:\nedSignature: {self.sign(part)}\nlength: {len(signed)}\n-->\n"
        feed.write_bytes(signed + end.encode())


def main() -> None:
    action, key_file, value = sys.argv[1:]
    with tempfile.TemporaryDirectory() as work:
        key = Key(Path(key_file), Path(work))
        if action == "check":
            if base64.b64encode(key.public.read_bytes()[-32:]).decode() != value:
                sys.exit("the signing key does not belong to the public key in the app")
        elif action == "sign":
            print(key.sign(Path(value)))
        elif action == "feed":
            key.sign_feed(Path(value))
        else:
            sys.exit(__doc__)


if __name__ == "__main__":
    main()
