"""Read-only smoke test: every GET the iPhone app makes returns the JSON keys its Swift models decode.

Usage: python ios/scripts/smoke_api.py [server]   (default http://localhost:7744)
Reads the token from ~/.config/lumo/serve.token and never prints it.
"""
import json
import sys
import urllib.request
from pathlib import Path

SERVER = sys.argv[1] if len(sys.argv) > 1 else "http://localhost:7744"
TOKEN = (Path.home() / ".config/lumo/serve.token").read_text().strip()

# Keys each Swift model requires (API.swift). Optional keys are left out.
MODELS = {
    "Channel": {"id", "name", "topic", "dm", "unread", "working"},
    "BoardMessage": {"id", "author", "body", "at", "replies"},
    "Member": {"handle", "kind", "display", "persona", "model", "directory"},
    "Repo": {"path", "name"},
    "Session": {"id", "title", "directory", "updated", "status", "model", "agent"},
    "DashTask": {"id", "group", "title", "body", "kind", "tags", "updated"},
    "LocalPR": {"id", "status", "source", "target", "title"},
    "Change": {"path", "staged", "unstaged", "code"},
    "Worktree": {"path", "head", "dirty"},
}


def get(path, **query):
    q = "&".join(f"{k}={urllib.parse.quote(str(v))}" for k, v in query.items())
    req = urllib.request.Request(f"{SERVER}{path}{'?' + q if q else ''}", headers={"Authorization": f"Bearer {TOKEN}"})
    with urllib.request.urlopen(req, timeout=15) as r:
        return json.load(r)


failures = 0


def check(label, rows, model):
    global failures
    if not isinstance(rows, list):
        print(f"FAIL {label}: expected a list, got {type(rows).__name__}")
        failures += 1
        return
    missing = {k for row in rows for k in MODELS[model] - row.keys()}
    status = "FAIL" if missing else "ok  "
    failures += bool(missing)
    print(f"{status} {label}: {len(rows)} rows" + (f", missing {sorted(missing)}" if missing else ""))


import urllib.parse  # noqa: E402

channels = get("/api/channels")
check("GET /api/channels", channels, "Channel")
for c in channels:
    check(f"GET /api/channels/{c['id']}/messages ({c['name']})", get(f"/api/channels/{c['id']}/messages"), "BoardMessage")
members = get("/api/members")
check("GET /api/members", members, "Member")
if not any(m["kind"] == "human" for m in members):
    print("FAIL /api/members: no human member (Home's '(you)' row and avatar need one)")
    failures += 1
repos = get("/api/repos")
check("GET /api/repos", repos, "Repo")
check("GET /api/sessions", get("/api/sessions"), "Session")
check("GET /api/tasks", get("/api/tasks", archive=0), "DashTask")
counts = get("/api/home/counts", repo=repos[0]["path"] if repos else "")
missing_counts = {"working", "tasks", "prs", "changes", "fuel", "skills", "automations"} - counts.keys()
print(("FAIL" if missing_counts else "ok  ") + " GET /api/home/counts" + (f", missing {sorted(missing_counts)}" if missing_counts else ""))
failures += bool(missing_counts)
if repos:
    repo = repos[0]["path"]
    check("GET /api/prs", get("/api/prs", repo=repo), "LocalPR")
    check("GET /api/changes", get("/api/changes", repo=repo, tree=repo), "Change")
    check("GET /api/worktrees", get("/api/worktrees", repo=repo), "Worktree")

print("PASS" if failures == 0 else f"FAIL ({failures})")
sys.exit(1 if failures else 0)
