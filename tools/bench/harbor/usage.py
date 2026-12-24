"""What a run used, read from each agent's own records and counted the same way.

Every reader returns the run's model requests, helpers' included, as
{model, fresh, read, write, hour, output, reasoning}: input charged whole,
input read from the cache, input written to it, how much of that is kept for
an hour, output with reasoning in it, and the reasoning by itself. `prompt` in a total is the first three together.
"""
import json
from pathlib import Path

CATALOG = Path(__file__).resolve().parents[3] / "crates/harlo-engine/catalog/models.json"
KEYS = ("fresh", "read", "write", "output", "reasoning")
# What Anthropic charges to keep written cache for an hour, over its input price; the catalog has the 5-minute price.
HOUR = 2


def request(model, hour=0, **counts):
    return {"model": model, "hour": hour, **{k: counts.get(k) or 0 for k in KEYS}}


def lines(path):
    for line in path.read_text(errors="replace").splitlines():
        try:
            yield json.loads(line)
        except ValueError:
            pass


def harlo(logs):
    found = []
    for told in json.loads((Path(logs) / "sessions.json").read_text())["messages"].values():
        for m in told:
            t = m.get("tokens") if m.get("type") == "assistant" else None
            if t and (t["input"] or t["output"] or t["cache"]["read"] or t["cache"]["write"]):
                found.append(request("gpt-6.2-sol", fresh=t["input"], read=t["cache"]["read"], write=t["cache"]["write"],
                                     output=t["output"], reasoning=t["reasoning"]))
    return found


def opencode(logs):
    found = []
    for m in json.loads((Path(logs) / "usage.json").read_text())["messages"]:
        t = m["tokens"]
        # Its output leaves the reasoning out.
        found.append(request("gpt-6.2-sol", fresh=t["input"], read=t["cache"]["read"], write=t["cache"]["write"],
                             output=t["output"] + t["reasoning"], reasoning=t["reasoning"]))
    return found


def codex(logs):
    found = []
    for path in sorted((Path(logs) / "sessions").rglob("*.jsonl")):
        before = None
        for line in lines(path):
            info = (line.get("payload") or {}).get("info") if line.get("type") == "event_msg" else None
            if not info or info.get("total_token_usage") == before:
                continue  # the same count told again
            before, t = info["total_token_usage"], info["last_token_usage"]
            read, write = t.get("cached_input_tokens", 0), t.get("cache_write_input_tokens", 0)
            found.append(request("gpt-6.2-sol", fresh=t["input_tokens"] - read - write, read=read, write=write,
                                 output=t["output_tokens"], reasoning=t.get("reasoning_output_tokens", 0)))
    return found


def claude(logs):
    """From its transcripts; a reply is written line by line, so the last count of each stands."""
    replies = {}
    for path in sorted((Path(logs) / "sessions/projects").rglob("*.jsonl")):
        for line in lines(path):
            m = line.get("message") or {}
            if line.get("type") == "assistant" and m.get("usage") and m.get("model") != "<synthetic>":
                u = m["usage"]
                hour = (u.get("cache_creation") or {}).get("ephemeral_1h_input_tokens") or 0
                replies[m["id"]] = request(m["model"], hour, fresh=u["input_tokens"], read=u.get("cache_read_input_tokens"),
                                           write=u.get("cache_creation_input_tokens"), output=u["output_tokens"])
    return list(replies.values())


def claude_said(logs):
    """Claude Code's own closing count, by model: a check on the transcripts, and what they leave out."""
    result = [x for x in lines(Path(logs) / "claude-code.txt") if x.get("type") == "result"]
    return result[-1].get("modelUsage", {}) if result else {}


def total(requests):
    out = {k: sum(r[k] for r in requests) for k in KEYS}
    return {"requests": len(requests), "prompt": out["fresh"] + out["read"] + out["write"], **out,
            "dollars": sum(dollars(r) for r in requests)}


def dollars(r):
    """At the price list for keys, from Harlo's catalog; a plan isn't billed so."""
    models = json.loads(CATALOG.read_text())
    cost = next((models[p]["models"][r["model"]]["cost"] for p in ("openai", "anthropic")
                 if r["model"] in models[p]["models"]), None)
    if cost is None:
        raise SystemExit(f"no price for {r['model']}")
    return (r["fresh"] * cost["input"] + (r["write"] - r["hour"]) * cost["cache_write"]
            + r["hour"] * cost["input"] * HOUR + r["read"] * cost["cache_read"]
            + r["output"] * cost["output"]) / 1e6


def aside(logs):
    """What Claude Code, asked by Harlo to name a session, used for that: no transcript has it."""
    found = []
    for path in sorted((Path(logs) / "side").glob("*.json")):
        for model, u in json.loads(path.read_text()).get("modelUsage", {}).items():
            found.append(request(u.get("canonicalModel", model), u.get("cacheCreationEphemeral1hInputTokens", 0),
                                 fresh=u["inputTokens"], read=u["cacheReadInputTokens"],
                                 write=u["cacheCreationInputTokens"], output=u["outputTokens"]))
    return found


READERS = {"harlo": harlo, "opencode": opencode, "codex": codex, "claude": claude, "harlo-claude": claude}
