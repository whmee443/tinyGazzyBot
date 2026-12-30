[English guide](README.md) · [Руководство на русском](README.ru.md)

# Roadmap

### Private replies without forwarding

**Proposed · outside v0.2.0.** The goal is to reply to a voice note in a one-to-one conversation with `.asr` and receive its transcript without forwarding the recording or using Guest Mode.

- [ ] Test Telegram Chat Automation in a consenting test chat. Verify whether the owner's outgoing reply includes the original voice note and whether the bot can download it.
- [ ] If that works, limit the feature to explicit requests from the owner in enabled chats. Decide who can see the transcript before enabling delivery.
- [ ] If the required media is unavailable, evaluate an optional user client separately. Document account access, local storage and revocation before offering it.

The current release uses the Bot API. It never asks for a phone login or Telegram user session.

### Ответ в личном диалоге без пересылки

**В планах · в v0.2.0 функции нет.** Хотим, чтобы в переписке двух людей можно было ответить на голосовое командой `.asr` и получить текст без пересылки и Guest Mode.

- [ ] С согласия участников проверить в тестовом чате, видит ли Telegram Chat Automation исходящий ответ владельца и даёт ли скачать исходное голосовое.
- [ ] Если доступ есть, обрабатывать только явные команды владельца в выбранных чатах. Заранее определить, кто увидит расшифровку.
- [ ] Если запись недоступна, отдельно рассмотреть опциональный юзербот. До запуска описать доступ к аккаунту, локальное хранение данных и отзыв доступа.

Текущая версия использует Bot API. Вход по номеру телефона и пользовательская сессия Telegram ей не нужны.
