"""Verify the on-chain policy, optionally checking that bad edits break the proofs."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
POLICY = Path("program/src/processor/internal/policy")
PROOFS = Path("verification")
FLAGS = ["--edition", "2021", "--crate-type", "lib", "--no-cheating"]

# Only touch temporary copies. The two sides of acceptance matter independently.
MUTATIONS = [
    ("Delegate rejects exact rent", "delegate.rs",
     "if balance < rent {", "if balance <= rent {"),
    ("Delegate loses the opening balance", "delegate.rs",
     "Ok(Opening {\n        balance,", "Ok(Opening {\n        balance: rent,"),
    ("Commit forgets the resize target", "commit.rs",
     "if new_len != target {", "if false {"),
    ("Commit leaves a pending resize", "commit.rs",
     "clear_resize: pending.is_some()", "clear_resize: false"),
]


def verifier():
    if "VERUS" in os.environ:
        return os.environ["VERUS"]
    if executable := shutil.which("verus"):
        return executable
    local = list((ROOT / "target/verus-tools").glob("verus-*/verus"))
    if len(local) == 1:
        return str(local[0])
    sys.exit("Set VERUS to the Verus executable. See verification/README.md.")


def self_test(command):
    with tempfile.TemporaryDirectory(prefix="dlp-verus-") as tmp:
        root = Path(tmp)
        shutil.copytree(ROOT / POLICY, root / POLICY)
        (root / PROOFS).mkdir()
        for source in (ROOT / PROOFS).glob("*.rs"):
            shutil.copy2(source, root / PROOFS)
        for name, filename, old, new in MUTATIONS:
            path = root / POLICY / filename
            original = path.read_text()
            if original.count(old) != 1:
                sys.exit(f"Update the self-test for {name}. Source pattern changed.")
            path.write_text(original.replace(old, new))
            result = subprocess.run(command, cwd=root, stdout=subprocess.PIPE,
                                    stderr=subprocess.STDOUT, text=True)
            path.write_text(original)
            # A compiler or setup error is never evidence that a contract worked.
            if result.returncode == 0 or "postcondition not satisfied" not in result.stdout:
                sys.exit(f"Expected a failing postcondition for {name}.\n{result.stdout}")
            print(f"Contract caught: {name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true",
                        help="also check four deliberately incorrect edits")
    args = parser.parse_args()
    executable = shutil.which(verifier())
    if not executable:
        sys.exit("Verus not found. See verification/README.md.")
    command = [str(Path(executable).absolute()), *FLAGS, PROOFS / "main.rs"]
    result = subprocess.run(command, cwd=ROOT)
    if result.returncode:
        sys.exit(result.returncode)
    if args.self_test:
        self_test(command)
