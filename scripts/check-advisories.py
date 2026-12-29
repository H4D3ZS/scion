#!/usr/bin/env python3
"""Checks that cargo-audit and cargo-deny accept the same advisories, each for a stated reason.

deny.toml is the list. Every entry there needs a reason with an expiry date and a mention in
docs/DEPENDENCY_ADVISORIES.md, and .cargo/audit.toml must repeat exactly its ids.
"""

import datetime
import pathlib
import re
import sys
import tomllib

AUDIT = ".cargo/audit.toml"
DENY = "deny.toml"
DOC = "docs/DEPENDENCY_ADVISORIES.md"


def problems(audit, deny, doc, today):
    """What is wrong with the two parsed files and the document, one line each."""
    found = []
    audit_table, deny_table = audit.get("advisories", {}), deny.get("advisories", {})
    # Other keys can hide advisories too: a severity threshold, or `unmaintained = "none"`.
    for name, table, allowed in ((AUDIT, audit_table, {"ignore"}), (DENY, deny_table, {"version", "ignore"})):
        for key in sorted(set(table) - allowed):
            found.append(f"{name}: [advisories] {key} is not allowed; accept advisories one by one")

    accepted = []
    for entry in deny_table.get("ignore", []):
        entry = entry if isinstance(entry, dict) else {"id": entry}
        name = entry.get("id")
        if name is None:
            found.append(f"{DENY}: {entry} has no id; a whole crate cannot be accepted")
            continue
        accepted.append(name)
        expiry = re.search(r"expires (\d{4}-\d{2}-\d{2})", entry.get("reason", ""))
        if expiry is None:
            found.append(f"{DENY}: {name} needs a reason that ends in `expires YYYY-MM-DD`")
        elif datetime.date.fromisoformat(expiry[1]) < today:
            found.append(f"{DENY}: {name} expired on {expiry[1]}; fix it or decide again")
        if name not in doc:
            found.append(f"{DOC}: {name} is accepted but not explained")

    ignored = audit_table.get("ignore", [])
    for name in sorted(set(accepted) - set(ignored)):
        found.append(f"{AUDIT}: {name} is missing; {DENY} accepts it")
    for name in sorted(set(ignored) - set(accepted)):
        found.append(f"{AUDIT}: {name} is ignored, but {DENY} does not accept it")
    return found


def main():
    root = pathlib.Path(__file__).resolve().parent.parent
    found = problems(
        tomllib.loads((root / AUDIT).read_text()),
        tomllib.loads((root / DENY).read_text()),
        (root / DOC).read_text(),
        datetime.date.today(),
    )
    print("\n".join(found) or "cargo-audit and cargo-deny accept the same advisories")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
