#!/usr/bin/env python3
"""
Inspect Arc's StorableArchiveItems.json structure.

Shows:
- Total items and breakdown (dict vs legacy string-ID format)
- Number of items with extractable URLs
- Auto-archived vs manually-archived counts
- Sample entry

Run:
  python3 inspect_archive.sh
"""

import json
from pathlib import Path

arc = Path.home() / "Library/Application Support/Arc"

# List all archive snapshot files
archives = sorted(arc.glob("StorableArchive*.json"))
print("Archive snapshot files:")
for f in archives:
    print(f"  {f.name}")

print()

# Load the canonical live archive
p = arc / "StorableArchiveItems.json"
data = json.load(open(p))
items = data["items"]

strings = [x for x in items if isinstance(x, str)]
dicts = [x for x in items if isinstance(x, dict)]
print(f"Total items: {len(items)}")
print(f"  Dict items (rich format): {len(dicts)}")
print(f"  String items (legacy IDs): {len(strings)}")

# Count URLs in dict items
tabs_in_dicts = [
    d for d in dicts
    if d.get("sidebarItem", {}).get("data", {}).get("tab", {}).get("savedURL")
]
print(f"\nDict items with URL: {len(tabs_in_dicts)}")
auto = sum(1 for d in tabs_in_dicts if d.get("reason") == "auto")
manual = sum(1 for d in tabs_in_dicts if d.get("reason") == "manual")
print(f"  Auto-archived: {auto}")
print(f"  Manually archived: {manual}")

# Cross-reference string IDs with sidebar
sidebar_p = arc / "StorableSidebar.json"
if sidebar_p.exists():
    sidebar = json.load(open(sidebar_p))
    item_lookup = {}
    for container in sidebar.get("sidebar", {}).get("containers", []):
        if isinstance(container, dict):
            for item in container.get("items", []):
                if isinstance(item, dict) and "id" in item:
                    item_lookup[item["id"]] = item
    found = sum(1 for s in strings if s in item_lookup)
    with_url = sum(1 for s in strings
                   if item_lookup.get(s, {}).get("data", {}).get("tab", {}).get("savedURL"))
    print(f"\nLegacy string IDs found in sidebar: {found}/{len(strings)}, with URL: {with_url}")

# Print a sample dict item
if dicts:
    print("\nSample dict item keys:")
    s = dicts[0]
    for k, v in s.items():
        if isinstance(v, dict):
            print(f"  {k}: {list(v.keys())}")
        else:
            print(f"  {k}: {repr(v)[:80]}")
