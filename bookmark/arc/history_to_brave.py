#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""
Merge Arc browser history into Brave browser history.

Both browsers use the same Chromium SQLite schema, so URLs are inserted
directly. Duplicates are skipped by URL. A backup of Brave's History file
is created before any changes are made.

IMPORTANT: Close both Arc and Brave before running this script.

Usage:
  uv run history_to_brave.py              # merge Arc history into Brave
  uv run history_to_brave.py --dry-run   # preview without writing
  uv run history_to_brave.py --limit 100 # import at most 100 URLs
"""

import argparse
import logging
import shutil
import sqlite3
import sys
from pathlib import Path

logging.basicConfig(
    level=logging.INFO,
    format="%(asctime)s  %(levelname)-8s %(message)s",
    datefmt="%H:%M:%S",
)
log = logging.getLogger(__name__)

# ── Default paths (macOS) ────────────────────────────────────────────────────

ARC_HISTORY_DEFAULT = (
    Path.home() / "Library/Application Support/Arc/User Data/Default/History"
)
BRAVE_HISTORY_DEFAULT = (
    Path.home()
    / "Library/Application Support/BraveSoftware/Brave-Browser/Default/History"
)


# ── Helpers ──────────────────────────────────────────────────────────────────


def find_brave_history() -> Path:
    """Return the first Brave History file found (Default or Profile N)."""
    base = Path.home() / "Library/Application Support/BraveSoftware/Brave-Browser"
    for candidate in sorted(base.glob("*/History")):
        return candidate
    return BRAVE_HISTORY_DEFAULT


def merge(arc_path: Path, brave_path: Path, dry_run: bool, limit: int | None) -> None:
    if not arc_path.exists():
        log.error("Arc History not found: %s", arc_path)
        sys.exit(1)
    if not brave_path.exists():
        log.error("Brave History not found: %s", brave_path)
        sys.exit(1)

    # ── Backup ───────────────────────────────────────────────────────────────
    backup = brave_path.with_suffix(".bak")
    if not dry_run:
        shutil.copy2(brave_path, backup)
        log.info("Backed up Brave history → %s", backup)

    # Work on a copy of Arc's file to avoid locking the original
    arc_tmp = brave_path.parent / "_arc_history_import_tmp"
    shutil.copy2(arc_path, arc_tmp)

    try:
        arc_conn = sqlite3.connect(arc_tmp)
        brave_conn = sqlite3.connect(brave_path)
        arc_conn.row_factory = sqlite3.Row
        brave_conn.row_factory = sqlite3.Row

        arc = arc_conn.cursor()
        brave = brave_conn.cursor()

        # Current max IDs in Brave (to avoid primary-key collisions)
        brave.execute("SELECT COALESCE(MAX(id), 0) FROM urls")
        max_url_id: int = brave.fetchone()[0]
        brave.execute("SELECT COALESCE(MAX(id), 0) FROM visits")
        max_visit_id: int = brave.fetchone()[0]

        # Existing URLs in Brave for deduplication
        brave.execute("SELECT url FROM urls")
        existing_urls: set[str] = {row[0] for row in brave.fetchall()}
        log.info("Brave: %d existing URLs", len(existing_urls))

        # All Arc URLs, newest-visited first
        arc.execute("SELECT * FROM urls ORDER BY last_visit_time DESC")
        arc_urls = [dict(row) for row in arc.fetchall()]
        new_urls = [u for u in arc_urls if u["url"] not in existing_urls]

        if limit is not None:
            new_urls = new_urls[:limit]

        log.info(
            "Arc: %d total URLs → %d new to import%s",
            len(arc_urls),
            len(new_urls),
            f" (capped at {limit})" if limit else "",
        )

        if not new_urls:
            log.info("Nothing to import.")
            return

        # ── Insert URLs ───────────────────────────────────────────────────────
        url_id_map: dict[int, int] = {}  # arc url.id → new brave url.id
        for i, row in enumerate(new_urls):
            new_id = max_url_id + i + 1
            url_id_map[row["id"]] = new_id
            if not dry_run:
                brave.execute(
                    """
                    INSERT OR IGNORE INTO urls
                        (id, url, title, visit_count, typed_count, last_visit_time, hidden)
                    VALUES (?, ?, ?, ?, ?, ?, ?)
                    """,
                    (
                        new_id,
                        row["url"],
                        row["title"],
                        row["visit_count"],
                        row["typed_count"],
                        row["last_visit_time"],
                        row["hidden"],
                    ),
                )

        # ── Insert visits for those URLs ──────────────────────────────────────
        arc_url_ids = set(url_id_map.keys())
        arc.execute("SELECT * FROM visits ORDER BY visit_time DESC")
        new_visits = [dict(r) for r in arc.fetchall() if r["url"] in arc_url_ids]
        log.info("Visits to import: %d", len(new_visits))

        if not dry_run:
            for i, row in enumerate(new_visits):
                brave.execute(
                    """
                    INSERT OR IGNORE INTO visits
                        (id, url, visit_time, from_visit, transition, segment_id, visit_duration)
                    VALUES (?, ?, ?, 0, ?, ?, ?)
                    """,
                    (
                        max_visit_id + i + 1,
                        url_id_map[row["url"]],
                        row["visit_time"],
                        row["transition"],
                        row.get("segment_id", 0),
                        row.get("visit_duration", 0),
                    ),
                )

            brave_conn.commit()
            log.info(
                "Done. Imported %d URLs and %d visits into Brave.",
                len(new_urls),
                len(new_visits),
            )
        else:
            log.info("[dry-run] Would import %d URLs and %d visits.", len(new_urls), len(new_visits))

    finally:
        arc_conn.close()
        brave_conn.close()
        arc_tmp.unlink(missing_ok=True)


# ── CLI ──────────────────────────────────────────────────────────────────────


def main() -> None:
    brave_default = find_brave_history()

    parser = argparse.ArgumentParser(
        description="Merge Arc browser history into Brave browser history."
    )
    parser.add_argument(
        "--arc",
        type=Path,
        default=ARC_HISTORY_DEFAULT,
        metavar="PATH",
        help=f"Path to Arc's History file (default: {ARC_HISTORY_DEFAULT})",
    )
    parser.add_argument(
        "--brave",
        type=Path,
        default=brave_default,
        metavar="PATH",
        help=f"Path to Brave's History file (default: {brave_default})",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Preview what would be imported without writing anything.",
    )
    parser.add_argument(
        "--limit",
        type=int,
        default=None,
        metavar="N",
        help="Import at most N URLs (newest visited first).",
    )
    args = parser.parse_args()

    log.info("Arc  history: %s", args.arc)
    log.info("Brave history: %s", args.brave)
    if args.dry_run:
        log.info("DRY RUN — no changes will be written")

    merge(args.arc, args.brave, dry_run=args.dry_run, limit=args.limit)


if __name__ == "__main__":
    main()
