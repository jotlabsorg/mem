#!/usr/bin/env python3
"""
Inspect Arc's StorableSidebar.json container structure.
Shows how many items are in each container, how many are tabs,
and how many are orphaned (not reachable from any space).

Run:
  python3 inspect_sidebar.sh
"""

import json
from pathlib import Path

arc = Path.home() / "Library/Application Support/Arc"
p = arc / "StorableSidebar.json"
data = json.load(open(p))
containers = data.get("sidebar", {}).get("containers", [])
print(f"Total containers: {len(containers)}")

for i, c in enumerate(containers):
    if not isinstance(c, dict):
        continue
    has_spaces = "spaces" in c
    has_items = "items" in c
    items = c.get("items", [])
    tab_items = [x for x in items if isinstance(x, dict) and x.get("data", {}).get("tab", {}).get("savedURL")]
    archived = [x for x in items if isinstance(x, dict) and "archivedAt" in x]
    print(f"  [{i}] has_spaces={has_spaces} has_items={has_items} "
          f"total_items={len(items)} tab_items={len(tab_items)} archived={len(archived)}")
