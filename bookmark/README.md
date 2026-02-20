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
