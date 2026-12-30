"""Run locally after messaging /start to a new bot. Prints private chat IDs only."""
import getpass
import json
import re
import urllib.request


def main():
    token = getpass.getpass("Bot token (hidden): ").strip()
    if not re.fullmatch(r"[0-9]+:[A-Za-z0-9_-]+", token):
        print("Invalid token format.")
        return 1
    try:
        with urllib.request.urlopen(f"https://api.telegram.org/bot{token}/getUpdates", timeout=15) as r:
            result = json.load(r)
    except Exception:
        print("Telegram request failed. Check the token and internet connection.")
        return 1
    chats = {}
    for update in result.get("result", []):
        msg = update.get("message", {})
        chat = msg.get("chat", {})
        if chat.get("type") == "private":
            chats[chat["id"]] = chat.get("username", "(no username)")
    if not chats:
        print("No private messages found. Open your new bot, send /start, then retry.")
        return 1
    for chat_id, username in chats.items():
        print(f"{username}: {chat_id}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
