"""Fail if a workspace crate breaks the dependency rule in docs/PLAN.md, section 3.2.

Usage: cargo metadata --format-version 1 --no-deps | python3 .github/scripts/check-crate-deps.py
"""

import json
import sys

FOUNDATION = {"ss-core"}
BASE = {"ss-store", "ss-media", "ss-speech", "ss-trust"}
UPPER = {"ss-pipeline", "ss-transcript", "ss-publish"}
APP = "ss-app"

# Internal crates each crate may depend on.
ALLOWED = {
    "ss-core": set(),
    **{name: FOUNDATION for name in BASE},
    **{name: FOUNDATION | BASE for name in UPPER},
    APP: FOUNDATION | BASE | UPPER,
}
# Only the app may use Tauri.
TAURI_PREFIXES = ("tauri", "wry", "tao")


def main() -> int:
    metadata = json.load(sys.stdin)
    members = {pkg["name"]: pkg for pkg in metadata["packages"]}
    problems = []
    for name, pkg in sorted(members.items()):
        if name not in ALLOWED:
            problems.append(f"{name}: not in the dependency rule; add it to this script")
            continue
        for dep in pkg["dependencies"]:
            dep_name = dep["name"]
            if dep.get("kind") == "dev":
                continue
            if dep_name in members and dep_name not in ALLOWED[name]:
                problems.append(f"{name} must not depend on {dep_name}")
            if name != APP and dep_name.startswith(TAURI_PREFIXES):
                problems.append(f"{name} must not depend on {dep_name}; only src-tauri uses Tauri")
    for problem in problems:
        print(f"::error::{problem}")
    if not problems:
        print(f"Dependency rule holds for {len(members)} crates.")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
