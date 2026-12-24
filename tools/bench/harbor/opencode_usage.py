"""In the container: writes what every OpenCode session used, helpers' included."""
import glob
import json
import sqlite3
import sys

[database] = [f for f in glob.glob(sys.argv[1] + "/opencode/*.db")]
c = sqlite3.connect(database)
sessions = [dict(zip(("id", "parent", "title"), row))
            for row in c.execute("select id, parent_id, title from session_v2")]
messages = []
for session, kind, data in c.execute("select session_id, type, data from session_message order by session_id, seq"):
    value = json.loads(data)
    if value.get("tokens"):
        messages.append({"session": session, "type": kind, "tokens": value["tokens"], "cost": value.get("cost"),
                         "model": value.get("model"), "time": value.get("time")})
columns = [r[1] for r in c.execute("pragma table_info(session_v2)") if r[1].startswith("tokens") or r[1] == "cost"]
totals = [dict(zip(columns, row)) for row in c.execute(f"select {', '.join(columns)} from session_v2")]
json.dump({"sessions": sessions, "messages": messages, "totals": totals}, open(sys.argv[2], "w"), indent=1)
