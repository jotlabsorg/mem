from collections import defaultdict
from urllib.parse import urlparse

INPUT = "atlas-tabs.txt"
OUTPUT = "atlas-bookmarks.html"

CATEGORIES = {
    "DB": ["btree", "lsm", "database", "15445", "bustub", "clickhouse", "arrow", "cs122"],
    "Rust": ["rust", "cargo", "crates", "rust-lang", "skiplist"],
    "Cursos": ["oreilly", "frontendmasters", "educative", "algo.monster", "neetcode"],
    "Video": ["frontendmasters", "youtube", "googlevideo"],
    "Infra": ["sentry", "teleport", "proxy", "infra", "github.com/orgs"],
    "ChatGPT": ["chatgpt.com", "claude.ai", "anthropic"],
}

def classify(url: str) -> str:
    lower = url.lower()
    for cat, keys in CATEGORIES.items():
        if any(k in lower for k in keys):
            return cat
    return "Misc"

groups = defaultdict(list)

with open(INPUT) as f:
    for line in f:
        url = line.strip()
        if not url.startswith("http"):
            continue
        groups[classify(url)].append(url)

with open(OUTPUT, "w") as out:
    out.write("""<!DOCTYPE NETSCAPE-Bookmark-file-1>
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Atlas Bookmarks</TITLE>
<H1>Atlas Bookmarks</H1>
<DL><p>
  <DT><H3>Exported Atlas</H3>
  <DL><p>
""")

    for cat, urls in groups.items():
        out.write(f'    <DT><H3>[{cat}]</H3>\n    <DL><p>\n')
        for u in sorted(set(urls)):
            title = urlparse(u).netloc
            out.write(f'      <DT><A HREF="{u}">{title}</A>\n')
        out.write("    </DL><p>\n")

    out.write("""  </DL><p>
</DL><p>
""")

print(f"Generated {OUTPUT}")
