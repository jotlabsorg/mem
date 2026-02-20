# Bookmark import

Scripts for bulk-importing bookmarks from various browsers into mem.

All scripts talk to the local mem API at `http://127.0.0.1:7745`. Make sure the server is running before importing:

```sh
cd mem
cargo run -p mem-server
```

## Arc Browser

```sh
cd arc
uv run migration.py --dry-run          # preview what will be imported
uv run migration.py                    # import pinned bookmarks
uv run migration.py --include-unpinned # include unpinned spaces
uv run migration.py --limit 10         # import first 10 only
uv run migration.py -v                 # verbose logging
```

The script reads Arc's `StorableSidebar.json` directly from `~/Library/Application Support/Arc/` (macOS) or the equivalent Windows path. For each bookmark it:

1. Fetches the page over HTTP
2. Extracts readable content using trafilatura
3. POSTs to `/api/capture` where the server chunks the text, generates embeddings, and stores everything in SQLite

Bookmarks with no extractable content (dead links, login walls, PDFs) are skipped. A 0.5s delay between requests avoids overwhelming the embedding model (configurable with `--delay`).

### Options

| Flag | Description |
|---|---|
| `--dry-run` | List bookmarks without sending anything |
| `--include-unpinned` | Include bookmarks from unpinned Arc spaces |
| `--offset N` | Skip first N bookmarks (resume from N+1) |
| `--limit N` | Import at most N bookmarks |
| `--delay S` | Seconds between requests (default: 0.5) |
| `-v, --verbose` | Show debug output including chunk/embedding details |

## Arc → Brave archive migration

Arc stores archived tabs (both auto-archived and manually archived) in
`StorableArchiveItems.json`. This script exports them to Brave as bookmarks
or history entries.

**Close both Arc and Brave before running `--to history`.**

```sh
cd arc

# Preview without writing anything
uv run archive_to_brave.py --to bookmarks --dry-run
uv run archive_to_brave.py --to history --dry-run

# Export all archived tabs as a Brave-importable bookmarks HTML file
uv run archive_to_brave.py --to bookmarks --out arc_archive.html
# Then in Brave: Settings → Bookmarks → Import bookmarks and settings → Bookmarks HTML File

# Write directly into Brave's History SQLite
uv run archive_to_brave.py --to history

# Only manually-archived tabs (not auto-expired ones)
uv run archive_to_brave.py --to bookmarks --filter manual
```

### Options

| Flag | Description |
|---|---|
| `--to bookmarks` | Write a Netscape HTML file for Brave to import |
| `--to history` | Write directly into Brave's History SQLite |
| `--filter all\|manual\|auto` | Which tabs to include (default: all) |
| `--out FILE` | Output HTML file name (default: arc_archive.html) |
| `--brave PATH` | Override Brave History file path |
| `--dry-run` | Preview without writing anything |

## Arc → Brave history migration

Copies Arc's browsing history into Brave. No server required — it operates directly on the Chromium SQLite `History` files.

**Close both Arc and Brave before running.**

```sh
cd arc

# Preview without writing anything
uv run history_to_brave.py --dry-run

# Import all history
uv run history_to_brave.py

# Import only the 500 most recently visited URLs
uv run history_to_brave.py --limit 500

# Custom paths (if auto-detection fails)
uv run history_to_brave.py \
  --arc   ~/Library/Application\ Support/Arc/User\ Data/Default/History \
  --brave ~/Library/Application\ Support/BraveSoftware/Brave-Browser/Default/History
```

A backup of Brave's `History` file is saved as `History.bak` in the same directory before any changes are made. Duplicates are skipped by URL, so re-running is safe.

### Options

| Flag | Description |
|---|---|
| `--dry-run` | Preview import counts without writing anything |
| `--limit N` | Import at most N URLs (newest visited first) |
| `--arc PATH` | Override Arc History file path |
| `--brave PATH` | Override Brave History file path |
