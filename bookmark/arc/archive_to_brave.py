#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""
Export Arc's archived tabs to Brave bookmarks (HTML) or Brave history (SQLite).

Arc stores archived tabs in StorableArchiveItems.json. Each entry contains the
URL, title, archive timestamp, and whether it was auto- or manually archived.

Outputs:
  --to bookmarks   Write a Netscape-format HTML file that Brave can import via
                   Settings → Bookmarks → Import bookmarks and settings
  --to history     Write directly into Brave's History SQLite file
                   (close Brave first)

Usage:
  uv run archive_to_brave.py --to bookmarks --dry-run
  uv run archive_to_brave.py --to bookmarks --out arc_archive.html
  uv run archive_to_brave.py --to bookmarks --filter manual
  uv run archive_to_brave.py --to history --dry-run
  uv run archive_to_brave.py --to history
"""

import argparse
import json
import logging
import os
import shutil
import sqlite3
import sys
import time
from dataclasses import dataclass
from pathlib import Path

logging.basicConfig(
    level=logging.INFO,
    format="%(asctime)s  %(levelname)-8s %(message)s",
    datefmt="%H:%M:%S",
)
log = logging.getLogger(__name__)

# Apple CFAbsoluteTime epoch offset (seconds from 1970-01-01 to 2001-01-01)
CF_EPOCH_OFFSET = 978307200
# Chromium time offset (seconds from 1601-01-01 to 1970-01-01)
CHROMIUM_EPOCH_OFFSET = 11_644_473_600


# ── Arc paths ─────────────────────────────────────────────────────────────────


def arc_root() -> Path:
    if os.name == "nt":
        parent = Path(os.path.expanduser(r"~\AppData\Local\Packages"))
        matches = [p for p in parent.glob("*") if p.name.startswith("TheBrowserCompany.Arc")]
        if len(matches) != 1:
            raise RuntimeError("Arc installation not found")
        return matches[0] / r"LocalCache\Local\Arc"
    return Path.home() / "Library/Application Support/Arc"


def brave_history_path() -> Path:
    base = Path.home() / "Library/Application Support/BraveSoftware/Brave-Browser"
    for candidate in sorted(base.glob("*/History")):
        return candidate
    return base / "Default/History"


# ── Data extraction ───────────────────────────────────────────────────────────


@dataclass
class ArchivedTab:
    title: str
    url: str
    archived_at: float | None  # Unix timestamp
    reason: str                # "auto" | "manual" | ""


def cf_to_unix(cf_time: float | None) -> float | None:
    """Convert Apple CFAbsoluteTime to Unix timestamp."""
    if cf_time is None:
        return None
    return cf_time + CF_EPOCH_OFFSET


def unix_to_chromium(unix_ts: float) -> int:
    """Convert Unix timestamp to Chromium time (microseconds since 1601-01-01)."""
    return int((unix_ts + CHROMIUM_EPOCH_OFFSET) * 1_000_000)


def extract_tabs(arc_root_path: Path, filter_reason: str) -> list[ArchivedTab]:
    archive_path = arc_root_path / "StorableArchiveItems.json"
    sidebar_path = arc_root_path / "StorableSidebar.json"

    if not archive_path.exists():
        log.error("StorableArchiveItems.json not found: %s", archive_path)
        sys.exit(1)

    data = json.loads(archive_path.read_text(encoding="utf-8"))
    items = data.get("items", [])

    # Build sidebar item lookup for legacy string-ID entries
    item_lookup: dict[str, dict] = {}
    if sidebar_path.exists():
        sidebar = json.loads(sidebar_path.read_text(encoding="utf-8"))
        for container in sidebar.get("sidebar", {}).get("containers", []):
            if isinstance(container, dict):
                for item in container.get("items", []):
                    if isinstance(item, dict) and "id" in item:
                        item_lookup[item["id"]] = item

    tabs: list[ArchivedTab] = []
    seen_urls: set[str] = set()

    for entry in items:
        url = title = ""
        archived_at_cf: float | None = None
        reason = ""

        if isinstance(entry, dict):
            # Rich format: full sidebarItem embedded in the entry
            si = entry.get("sidebarItem", {})
            url = si.get("data", {}).get("tab", {}).get("savedURL", "")
            title = si.get("title") or si.get("data", {}).get("tab", {}).get("savedTitle") or url
            archived_at_cf = entry.get("archivedAt")
            reason = entry.get("reason", "")

        elif isinstance(entry, str):
            # Legacy format: just an ID, cross-reference with sidebar
            item = item_lookup.get(entry, {})
            url = item.get("data", {}).get("tab", {}).get("savedURL", "")
            title = item.get("title") or item.get("data", {}).get("tab", {}).get("savedTitle") or url

        if not url or url in seen_urls:
            continue

        if filter_reason != "all" and reason and reason != filter_reason:
            continue

        seen_urls.add(url)
        tabs.append(ArchivedTab(
            title=title or url,
            url=url,
            archived_at=cf_to_unix(archived_at_cf),
            reason=reason,
        ))

    return tabs


# ── Output: Brave bookmarks HTML ──────────────────────────────────────────────


def write_bookmarks_html(tabs: list[ArchivedTab], out_path: Path) -> None:
    now = int(time.time())
    lines = [
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>",
        '<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">',
        "<TITLE>Arc Archive</TITLE>",
        "<H1>Arc Archive</H1>",
        "<DL><p>",
        "    <DT><H3>Arc Archive</H3>",
        "    <DL><p>",
    ]
    for tab in tabs:
        add_date = int(tab.archived_at) if tab.archived_at else now
        safe_title = (
            tab.title.replace("&", "&amp;").replace('"', "&quot;")
            .replace("<", "&lt;").replace(">", "&gt;")
        )
        lines.append(f'        <DT><A HREF="{tab.url}" ADD_DATE="{add_date}">{safe_title}</A>')

    lines += ["    </DL><p>", "</DL><p>"]
    out_path.write_text("\n".join(lines), encoding="utf-8")
    log.info("Wrote %d bookmarks to %s", len(tabs), out_path)
    log.info(
        "Import into Brave: Settings → Bookmarks → "
        "Import bookmarks and settings → Bookmarks HTML File"
    )


# ── Output: Brave History SQLite ──────────────────────────────────────────────


def write_brave_history(tabs: list[ArchivedTab], brave_hist: Path, dry_run: bool) -> None:
    if not brave_hist.exists():
        log.error("Brave History not found: %s", brave_hist)
        sys.exit(1)

    if not dry_run:
        backup = brave_hist.with_suffix(".bak")
        shutil.copy2(brave_hist, backup)
        log.info("Backed up Brave history → %s", backup)

    now_chromium = unix_to_chromium(time.time())

    conn = sqlite3.connect(brave_hist)
    cur = conn.cursor()

    cur.execute("SELECT COALESCE(MAX(id), 0) FROM urls")
    max_url_id: int = cur.fetchone()[0]
    cur.execute("SELECT COALESCE(MAX(id), 0) FROM visits")
    max_visit_id: int = cur.fetchone()[0]

    cur.execute("SELECT url FROM urls")
    existing_urls: set[str] = {row[0] for row in cur.fetchall()}

    new_tabs = [t for t in tabs if t.url not in existing_urls]
    log.info("Brave: %d existing URLs", len(existing_urls))
    log.info("Archive tabs: %d total, %d new to import", len(tabs), len(new_tabs))

    if not new_tabs:
        log.info("Nothing to import.")
        conn.close()
        return

    if not dry_run:
        for i, tab in enumerate(new_tabs):
            new_url_id = max_url_id + i + 1
            visit_time = (
                unix_to_chromium(tab.archived_at) if tab.archived_at else now_chromium
            )
            cur.execute(
                """
                INSERT OR IGNORE INTO urls
                    (id, url, title, visit_count, typed_count, last_visit_time, hidden)
                VALUES (?, ?, ?, 1, 0, ?, 0)
                """,
                (new_url_id, tab.url, tab.title, visit_time),
            )
            cur.execute(
                """
                INSERT OR IGNORE INTO visits
                    (id, url, visit_time, from_visit, transition, segment_id, visit_duration)
                VALUES (?, ?, ?, 0, 0, 0, 0)
                """,
                (max_visit_id + i + 1, new_url_id, visit_time),
            )
        conn.commit()
        log.info("Done. Imported %d tabs into Brave history.", len(new_tabs))
    else:
        log.info("[dry-run] Would import %d tabs into Brave history.", len(new_tabs))

    conn.close()


# ── CLI ───────────────────────────────────────────────────────────────────────


def main() -> None:
    brave_default = brave_history_path()

    parser = argparse.ArgumentParser(
        description="Export Arc archive tabs to Brave bookmarks or history."
    )
    parser.add_argument(
        "--to",
        choices=["bookmarks", "history"],
        required=True,
        help="Output target: 'bookmarks' (HTML for import) or 'history' (Brave SQLite)",
    )
    parser.add_argument(
        "--filter",
        choices=["all", "manual", "auto"],
        default="all",
        help="Which archived tabs to include (default: all)",
    )
    parser.add_argument(
        "--out",
        type=Path,
        default=Path("arc_archive.html"),
        metavar="FILE",
        help="Output HTML file for --to bookmarks (default: arc_archive.html)",
    )
    parser.add_argument(
        "--brave",
        type=Path,
        default=brave_default,
        metavar="PATH",
        help=f"Brave History file (default: {brave_default})",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Preview what would be imported without writing anything.",
    )
    args = parser.parse_args()

    root = arc_root()
    log.info("Arc data: %s", root)
    tabs = extract_tabs(root, filter_reason=args.filter)
    log.info("Found %d archived tabs (filter: %s)", len(tabs), args.filter)

    if not tabs:
        log.info("No archived tabs found.")
        return

    if args.to == "bookmarks":
        if args.dry_run:
            for i, t in enumerate(tabs, 1):
                print(f"  {i:5d}  [{t.reason:6s}]  {t.title[:60]:<60s}  {t.url[:80]}")
            log.info("[dry-run] Would write %d bookmarks to %s", len(tabs), args.out)
        else:
            write_bookmarks_html(tabs, args.out)

    elif args.to == "history":
        log.info("Brave history: %s", args.brave)
        write_brave_history(tabs, args.brave, dry_run=args.dry_run)


if __name__ == "__main__":
    main()
