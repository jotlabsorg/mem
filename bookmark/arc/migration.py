#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = [
#     "requests",
#     "trafilatura",
# ]
# ///
"""
Import Arc browser bookmarks into mem.

Reads Arc's StorableSidebar.json, fetches page content for each bookmark,
and sends it to the local mem API for chunking + embedding.

Usage:
  uv run migration.py                     # import pinned bookmarks
  uv run migration.py --include-unpinned  # include unpinned spaces
  uv run migration.py --dry-run           # preview without sending
  uv run migration.py --limit 10          # import first 10 only
"""

import argparse
import concurrent.futures
import json
import logging
import os
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Dict, List, Optional, Union

import requests
import trafilatura

API_BASE = "http://127.0.0.1:7745"
REQUEST_TIMEOUT = 30
DELAY_BETWEEN_REQUESTS = 0.5


# --- Data model ---

@dataclass
class Bookmark:
    title: str
    url: str


@dataclass
class BookmarkFolder:
    title: str
    children: List[Union["Bookmark", "BookmarkFolder"]] = field(default_factory=list)


@dataclass
class Space:
    name: str
    container_id: str
    is_pinned: bool


# --- Arc data reader ---

class ArcDataReader:
    FILENAME = "StorableSidebar.json"

    @classmethod
    def get_arc_data_path(cls) -> Path:
        if os.name == "nt":
            arc_root_parent = Path(os.path.expanduser(r"~\AppData\Local\Packages"))
            arc_root_paths = [
                f for f in arc_root_parent.glob("*")
                if f.name.startswith("TheBrowserCompany.Arc")
            ]
            if len(arc_root_paths) != 1:
                raise RuntimeError("Arc installation not found or multiple installations detected")
            return arc_root_paths[0] / r"LocalCache\Local\Arc" / cls.FILENAME
        else:
            return Path(os.path.expanduser("~/Library/Application Support/Arc/")) / cls.FILENAME

    @classmethod
    def read_data(cls) -> Dict:
        current_file = Path(cls.FILENAME)
        if current_file.exists():
            logging.info(f"Reading {cls.FILENAME} from current directory")
            with current_file.open("r", encoding="utf-8") as f:
                return json.load(f)

        library_path = cls.get_arc_data_path()
        if library_path.exists():
            logging.info(f"Reading {cls.FILENAME} from {library_path.parent}")
            with library_path.open("r", encoding="utf-8") as f:
                return json.load(f)

        raise FileNotFoundError(
            f'Could not find "{cls.FILENAME}" in current directory or {library_path.parent}'
        )


# --- Arc data parser ---

class ArcDataParser:
    def __init__(self, data: Dict, include_unpinned: bool = False):
        self.data = data
        self.include_unpinned = include_unpinned
        self.item_lookup = {}

    def parse(self) -> List[BookmarkFolder]:
        containers = self.data["sidebar"]["containers"]
        all_folders = []

        for idx, container in enumerate(containers):
            if not isinstance(container, dict):
                continue
            if "spaces" not in container or "items" not in container:
                continue

            logging.info(f"Processing container {idx}...")
            spaces = self._parse_spaces(container["spaces"])
            self.item_lookup = {
                item["id"]: item
                for item in container["items"]
                if isinstance(item, dict)
            }
            folders = self._convert_spaces_to_folders(spaces)
            all_folders.extend(folders)

        return all_folders

    def _parse_spaces(self, spaces_data: List) -> List[Space]:
        spaces = []
        unnamed_counter = 1

        for space_data in spaces_data:
            if not isinstance(space_data, dict) or "newContainerIDs" not in space_data:
                continue

            title = space_data.get("title", f"Space {unnamed_counter}")
            if "title" not in space_data:
                unnamed_counter += 1

            containers = space_data.get("newContainerIDs", [])
            for i, container in enumerate(containers):
                if isinstance(container, dict) and i + 1 < len(containers):
                    spaces.append(Space(
                        name=title,
                        container_id=str(containers[i + 1]),
                        is_pinned="pinned" in container,
                    ))

        return spaces

    def _convert_spaces_to_folders(self, spaces: List[Space]) -> List[BookmarkFolder]:
        folders = []
        for space in spaces:
            if not self.include_unpinned and not space.is_pinned:
                continue
            children = self._build_folder_tree(space.container_id)
            if children:
                label = space.name if space.is_pinned else f"{space.name} (Unpinned)"
                folders.append(BookmarkFolder(title=label, children=children))
        return folders

    def _build_folder_tree(self, parent_id: str) -> List[Union[Bookmark, BookmarkFolder]]:
        children = []
        for item_id, item in self.item_lookup.items():
            if item.get("parentID") != parent_id:
                continue

            if "data" in item and "tab" in item["data"]:
                tab = item["data"]["tab"]
                title = item.get("title") or tab.get("savedTitle") or "Untitled"
                url = tab.get("savedURL") or ""
                if url:
                    children.append(Bookmark(title=title, url=url))

            elif "title" in item:
                sub = self._build_folder_tree(item_id)
                children.append(BookmarkFolder(title=item["title"], children=sub))

        return children


# --- Helpers ---

def flatten_bookmarks(items: List[Union[Bookmark, BookmarkFolder]]) -> List[Bookmark]:
    """Recursively collect all Bookmark objects from a nested structure."""
    result = []
    for item in items:
        if isinstance(item, Bookmark):
            result.append(item)
        elif isinstance(item, BookmarkFolder):
            result.append(Bookmark(title=item.title, url=""))
            result.extend(flatten_bookmarks(item.children))
    result = [b for b in result if b.url]
    return result


def fetch_content(url: str) -> Optional[str]:
    """Fetch a URL and extract readable text using trafilatura."""
    try:
        downloaded = trafilatura.fetch_url(url)
        if not downloaded:
            return None
        text = trafilatura.extract(downloaded, include_comments=False, include_tables=True)
        return text
    except Exception as e:
        logging.warning(f"Failed to extract content from {url}: {e}")
        return None


def send_to_mem(url: str, title: str, content: str, note: Optional[str] = None) -> str:
    """POST a captured page to the mem API. Returns 'ok', 'exists', or 'failed'."""
    payload = {
        "url": url,
        "title": title,
        "content_text": content,
    }
    if note:
        payload["note"] = note

    try:
        resp = requests.post(
            f"{API_BASE}/api/capture",
            json=payload,
            timeout=REQUEST_TIMEOUT,
        )
        if resp.ok:
            data = resp.json()
            logging.debug(f"  stored id={data.get('id')} chunks={data.get('chunks')}")
            return "ok"
        elif resp.status_code == 409:
            logging.debug(f"  already exists, skipping")
            return "exists"
        else:
            logging.warning(f"  API returned {resp.status_code}: {resp.text[:200]}")
            return "failed"
    except requests.ConnectionError:
        logging.error(f"  Cannot connect to mem API at {API_BASE}. Is the server running?")
        return "failed"
    except Exception as e:
        logging.error(f"  API request failed: {e}")
        return "failed"


# --- Main ---

def main():
    parser = argparse.ArgumentParser(
        description="Import Arc browser bookmarks into mem.",
    )
    parser.add_argument(
        "--include-unpinned", action="store_true",
        help="include unpinned spaces",
    )
    parser.add_argument(
        "--dry-run", action="store_true",
        help="list bookmarks without sending to API",
    )
    parser.add_argument(
        "--offset", type=int, default=0,
        help="skip the first N bookmarks (resume from N+1)",
    )
    parser.add_argument(
        "--limit", type=int, default=0,
        help="max number of bookmarks to import (0 = all)",
    )
    parser.add_argument(
        "--delay", type=float, default=DELAY_BETWEEN_REQUESTS,
        help=f"seconds between requests in sequential mode (default: {DELAY_BETWEEN_REQUESTS})",
    )
    parser.add_argument(
        "--workers", type=int, default=5,
        help="number of parallel workers (1 = sequential, default: 5)",
    )
    parser.add_argument(
        "-v", "--verbose", action="store_true",
        help="enable debug logging",
    )
    args = parser.parse_args()

    logging.basicConfig(
        level=logging.DEBUG if args.verbose else logging.INFO,
        format="%(asctime)s %(levelname)-5s %(message)s",
        datefmt="%H:%M:%S",
    )

    # Check API is reachable before starting
    if not args.dry_run:
        try:
            resp = requests.get(f"{API_BASE}/api/health", timeout=5)
            if resp.status_code != 200:
                logging.error(f"mem API health check failed ({resp.status_code})")
                sys.exit(1)
        except requests.ConnectionError:
            logging.error(f"Cannot connect to mem API at {API_BASE}. Start the server first:")
            logging.error("  cd mem && cargo run -p mem-server")
            sys.exit(1)

    # Read and parse Arc data
    data = ArcDataReader.read_data()
    arc_parser = ArcDataParser(data, include_unpinned=args.include_unpinned)
    folders = arc_parser.parse()
    bookmarks = flatten_bookmarks(folders)

    # Deduplicate by URL
    seen = set()
    unique = []
    for b in bookmarks:
        if b.url not in seen:
            seen.add(b.url)
            unique.append(b)
    bookmarks = unique

    if args.offset > 0:
        bookmarks = bookmarks[args.offset:]
    if args.limit > 0:
        bookmarks = bookmarks[: args.limit]

    logging.info(f"Found {len(bookmarks)} unique bookmarks to import")

    if args.dry_run:
        for i, b in enumerate(bookmarks, 1):
            print(f"  {i:4d}  {b.title[:60]:<60s}  {b.url[:80]}")
        logging.info("Dry run complete. No requests sent.")
        return

    # Import
    ok = 0
    skipped = 0
    failed = 0
    total = len(bookmarks)

    def process_bookmark(index: int, b: Bookmark) -> str:
        logging.info(f"[{index}/{total}] {b.title[:70]}")
        logging.info(f"  {b.url}")

        content = fetch_content(b.url)
        if not content or len(content.strip()) < 50:
            logging.warning(f"  skipped (no extractable content)")
            return "skipped"

        result = send_to_mem(b.url, b.title, content)
        return "skipped" if result == "exists" else result

    workers = max(1, args.workers)

    if workers == 1:
        for i, b in enumerate(bookmarks, 1):
            result = process_bookmark(i, b)
            if result == "ok":
                ok += 1
            elif result == "skipped":
                skipped += 1
            else:
                failed += 1
            if args.delay > 0 and i < total:
                time.sleep(args.delay)
    else:
        logging.info(f"Running with {workers} parallel workers")
        with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
            futures = {
                pool.submit(process_bookmark, i, b): b
                for i, b in enumerate(bookmarks, 1)
            }
            for future in concurrent.futures.as_completed(futures):
                result = future.result()
                if result == "ok":
                    ok += 1
                elif result == "skipped":
                    skipped += 1
                else:
                    failed += 1

    logging.info(f"Done. imported={ok}  skipped={skipped}  failed={failed}")


if __name__ == "__main__":
    main()
