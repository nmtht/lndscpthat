"""Send a deliberately recorded sprint milestone to the owner's configured Telegram chat."""
import json
import os
import pathlib
import re
import subprocess
import sys
import urllib.error
import urllib.request

MARKER = re.compile(r"notifications/(?:sprint-[1-9][0-9]*|test-[a-zA-Z0-9-]+)\.json\Z")
COMMIT = re.compile(r"[0-9a-f]{40}\Z")


def marker_paths(before, after):
    if not COMMIT.fullmatch(before) or not COMMIT.fullmatch(after):
        raise ValueError("Invalid push commit IDs")
    if before == "0" * 40:
        # Never replay old notifications when creating a branch.
        return []
    output = subprocess.check_output(
        ["git", "diff", "--name-only", "--diff-filter=A", before, after, "--", "notifications/"],
        text=True,
    )
    return sorted(p for p in output.splitlines() if MARKER.fullmatch(p))


def message(path, repository, sha):
    data = json.loads(pathlib.Path(path).read_text(encoding="utf-8"))
    title, summary = data["title"], data["summary"]
    if not isinstance(title, str) or not isinstance(summary, str) or not title.strip() or not summary.strip():
        raise ValueError("Marker requires text title and summary")
    if len(title) > 160 or len(summary) > 1800:
        raise ValueError("Marker is too long")
    if not re.fullmatch(r"[a-zA-Z0-9_.-]+/[a-zA-Z0-9_.-]+", repository) or not COMMIT.fullmatch(sha):
        raise ValueError("Invalid repository or commit")
    return f"🌳 LandscapeZ\n{title}\n\n{summary}\n\nhttps://github.com/{repository}/commit/{sha}"


def send(token, chat_id, text):
    # The token is passed via environment, not placed in logs or in command-line arguments.
    if not re.fullmatch(r"[0-9]+:[A-Za-z0-9_-]+", token) or not re.fullmatch(r"[0-9]+", chat_id):
        raise ValueError("Invalid bot token or private chat ID")
    request = urllib.request.Request(
        f"https://api.telegram.org/bot{token}/sendMessage",
        data=json.dumps({"chat_id": chat_id, "text": text, "link_preview_options": {"is_disabled": True}}).encode(),
        headers={"Content-Type": "application/json"}, method="POST",
    )
    try:
        with urllib.request.urlopen(request, timeout=15) as response:
            if not json.load(response).get("ok"):
                raise RuntimeError("Telegram rejected message")
    except (urllib.error.URLError, TimeoutError, ValueError):
        # Never expose an exception that may embed the secret-bearing URL.
        raise RuntimeError("Telegram API request failed; check the bot, chat ID and network") from None


def main():
    paths = marker_paths(os.environ["BEFORE"], os.environ["AFTER"])
    if not paths:
        print("No newly added milestone marker; nothing sent.")
        return 0
    token, chat_id = os.getenv("TELEGRAM_BOT_TOKEN"), os.getenv("TELEGRAM_CHAT_ID")
    if not token or not chat_id:
        print("Telegram secrets are not configured; no message sent.", file=sys.stderr)
        return 1
    for path in paths:
        send(token, chat_id, message(path, os.environ["GITHUB_REPOSITORY"], os.environ["AFTER"]))
        print(f"Telegram accepted {path}")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, KeyError, ValueError, RuntimeError) as exc:
        print(f"Notification failed: {exc}", file=sys.stderr)
        sys.exit(1)
