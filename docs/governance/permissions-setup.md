# Разделение полномочий и подключение Codex Review (`AG-06`)

**Статус:** автономное слияние PR **ВЫКЛЮЧЕНО**. Сейчас в `MaxRust-Labs/max-rust` единственный коллаборатор — `@stipic159` (`admin`).

## Фактическое состояние GitHub (проверено read-only)

- Репозиторий: `MaxRust-Labs/max-rust` (`public`), организация `MaxRust-Labs` (план `free`).
- Коллабораторы: только `stipic159` (`admin`).
- Установленное GitHub App: **`chatgpt-codex-connector`** (`app_id = 1144995`, установка `193791741`, доступ ко всем репозиториям организации).
- Права `chatgpt-codex-connector`:
  - `contents: write`
  - `workflows: write`
  - `actions: write`
  - `pull_requests: write`
  - `issues: write`
  - `checks: read`, `statuses: read`, `metadata: read`

> **Важно по безопасности (`AG-06`):** поскольку у `chatgpt-codex-connector` есть права `contents: write` и `workflows: write`, оно **не изолировано только на чтение** на уровне GitHub App.
> Поэтому:
> 1. Используйте Codex Review как **независимого ревьюера** (по правилам `.agents/skills/independent-review/SKILL.md`), который пишет комментарии/ревью и **не пушит** правки в ту же ветку, что и автор.
> 2. Не давайте одному и тому же агенту одновременно роль автора и роль утверждающего ревьюера на одном PR.
> 3. Все критические изменения (`.github/**`, `scripts/**`, публичный API, миграции БД, `#[ignore]`/удаление тестов, эталоны/пороги бенчмарков) по-прежнему требуют **личного одобрения владельца `@stipic159`**.

## Целевые три роли

| Роль | Кто выполняет | Допустимые действия | Запрещено |
| :--- | :--- | :--- | :--- |
| **Author** | Агент-автор (отдельная ветка `agent/*`) | Создавать ветки `agent/*`, открывать PR, прикладывать доказательства и тесты | Прямой/force push в `main`, права `admin`, токен владельца, одобрение собственного PR |
| **Reviewer** | **Codex Review** (`@codex review` / auto-review) | Чистый контекст: diff + задача + вывод CI + `agent_docs/`; публикация `APPROVE`/`REQUEST_CHANGES` с замечаниями | Пуш в ветку автора, изменение CI/правил, обход `CODEOWNERS` для критических PR |
| **Merge Service** | Владелец `@stipic159` (пока ручной merge); позже — отдельный защищённый workflow/App | Проверка всех обязательных check runs, актуального `head.sha`, ревью и `CODEOWNERS` перед merge | Выполнение кода PR с секретами, merge без актуальных проверок |

## Настройка Codex Review как ревьюера

1. В настройках Codex (ChatGPT/Codex GitHub integration) включите **Code Review** для `MaxRust-Labs/max-rust` (либо вызывайте вручную комментарием `@codex review` на PR).
2. После того как изменения с `agent_docs/` и `.agents/skills/independent-review/SKILL.md` попадут в `main`, Codex будет видеть эти правила автоматически (а также можно ссылаться на `.agents/skills/independent-review/SKILL.md` в custom review guidelines в настройках Codex).
3. Если позже понадобится строгое разделение на уровне прав GitHub — создайте отдельный GitHub App (read-only + `pull_requests: write`) для ревью и отдельный для Author, а `chatgpt-codex-connector` ограничьте до конкретных репозиториев/роли.

## Условие включения автономного слияния

Автономное слияние обычных PR можно включать **только после**:
1. Раздельных учётных записей/Apps для Author и Reviewer (и Merge Service).
2. Включения защиты `main` по [main-protection.json](main-protection.json) (`AG-07`).
3. Успешного прохождения всех 8 проверочных сценариев из [ag-08-verification-plan.md](ag-08-verification-plan.md) (`AG-08`).
