
# 1) Point to your Atlas user profile
SESS=~/Library/"Application Support"/com.openai.atlas/browser-data/host/user-YdVxG0opvoy9JN7vRXwMmtEC__2617b764-541a-4043-8b0f-52c9cdd8a294/Sessions/
# 2) Dump unique URLs found in all saved tab snapshots
strings "$SESS"/Tabs_* \
  | rg -o 'https?://[^[:space:]"'"'"'<>]+' \
  | sed 's/[),.]$//' \
  | sort -u > ~/Desktop/atlas-tabs.txt

# 3) Open results
wc -l ~/Desktop/atlas-tabs.txt
head -n 50 ~/Desktop/atlas-tabs.txt
