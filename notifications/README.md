# Telegram milestone notifications (opt-in)

The `Telegram sprint update` workflow sends only when a new `notifications/sprint-N.json` or `notifications/test-*.json` marker is added on `dot/**`. Build pushes and pull requests do not send messages. Do not retry an uncertain delivery: Telegram may have accepted it. Do not include private data in markers; this repository is public.

1. In Telegram, contact [@BotFather](https://t.me/BotFather), create a dedicated bot with `/newbot`, and securely keep its token. Open the bot and send `/start` from your own account.
2. In your local terminal, from this repo, run `python3 scripts/telegram_chat_id.py`. Paste the token into the hidden prompt (not this chat and not the command line). Check that the output username is yours, then copy that numeric private chat ID.
3. In repository Settings → Secrets and variables → Actions, create two repository secrets: `TELEGRAM_BOT_TOKEN` (bot token) and `TELEGRAM_CHAT_ID` (your private chat ID). Never commit the values or send them to anyone in chat.
4. Confirm to Dot that the secrets are set. A fresh test marker can then be added and the workflow run checked. Delivery is confirmed only when Telegram returns success and the owner sees the message.

Example marker (do not create a real sprint marker until the gate status has been verified):

```json
{"title":"Спринт 1: результат","summary":"Что проверено, какие проверки остаются, и статус gate."}
```
