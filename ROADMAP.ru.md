[English](ROADMAP.md) · [Русский](ROADMAP.ru.md) · [Все планы](https://github.com/MaxRust-Labs/.github/blob/main/ROADMAP.ru.md) · [0.2.0 · архив](https://github.com/MaxRust-Labs/max-rust/milestone/1)

# MaxRust · План до 1.0.0

Самостоятельная библиотека мобильного протокола MAX для Rust. MaxGram и MaxCLI используют её напрямую. Версия официального MAX, тег SDK и версии приложений меняются независимо.

**[v0.50.0](CHANGELOG.md)** · [0.2.0](docs/sdk-0.2.md) · [MaxGram](https://github.com/MaxRust-Labs/max-android/blob/main/ROADMAP.ru.md)

Общая тема помогает найти связанные проверки. Номер этапа SDK не задаёт минимальную версию зависимости. Сначала проверяем закреплённый тег. MaxGram выпускается независимо. Для изменений интерфейса, навигации и локального состояния оставляем тег SDK и Cargo.lock без изменений. Если метод уже есть в Rust, достаточно доработать мост в max-android и заново собрать Kotlin bindings и .so из одной ревизии. Новый тег MaxRust нужен только при подтверждённом пробеле или дефекте в самой библиотеке, если подходящего тега ещё нет.

В таблице указаны плановые шаги до каждого минора. Тег подтверждает выпуск. Нумерация шагов может сдвигаться при срочном исправлении только внутри SDK.

| Шаги | MaxRust | MaxGram |
|---|---|---|
| 0.1.2–0.1.9 | [0.2.0 · Mobile SDK](docs/roadmap/0.2.0.ru.md) | [0.2.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.2.0.ru.md) |
| 0.2.1–0.2.6 | [0.3.0 · Надёжная переписка](docs/roadmap/0.3.0.ru.md) | [0.3.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.3.0.ru.md) |
| 0.3.1–0.3.5 | [0.4.0 · Чаты и папки](docs/roadmap/0.4.0.ru.md) | [0.4.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.4.0.ru.md) |
| 0.4.1–0.4.5 | [0.5.0 · Семантика сообщений](docs/roadmap/0.5.0.ru.md) | [0.5.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.5.0.ru.md) |
| 0.5.1–0.5.5 | [0.6.0 · Передача файлов](docs/roadmap/0.6.0.ru.md) | [0.6.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.6.0.ru.md) |
| 0.6.1–0.6.5 | [0.7.0 · Голосовые и интерактивные сообщения](docs/roadmap/0.7.0.ru.md) | [0.7.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.7.0.ru.md) |
| 0.7.1–0.7.6 | [0.8.0 · Поиск и контакты](docs/roadmap/0.8.0.ru.md) | [0.8.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.8.0.ru.md) |
| 0.8.1–0.8.5 | [0.9.0 · Группы и каналы](docs/roadmap/0.9.0.ru.md) | [0.9.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.9.0.ru.md) |
| 0.9.1–0.9.5 | [0.10.0 · Соединение и фон](docs/roadmap/0.10.0.ru.md) | [0.10.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.10.0.ru.md) |
| 0.10.1–0.10.5 | [0.11.0 · Сессии и приватность](docs/roadmap/0.11.0.ru.md) | [0.11.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.11.0.ru.md) |
| 0.11.1–0.11.6 | [0.12.0 · Звонки и истории](docs/roadmap/0.12.0.ru.md) | [0.12.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.12.0.ru.md) |
| 0.12.1–0.12.5 | [0.13.0 · Стабилизация SDK](docs/roadmap/0.13.0.ru.md) | [0.13.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.13.0.ru.md) |
| 0.13.1–0.13.5 | [0.14.0 · Чаты, галерея и диапазоны удаления](docs/roadmap/0.14.0.ru.md) | — |
| 0.14.1–0.14.4 | [0.15.0 · Закрепы и ветки комментариев](docs/roadmap/0.15.0.ru.md) | — |
| 0.15.1–0.15.4 | [0.16.0 · Опросы, предпросмотр и модерация](docs/roadmap/0.16.0.ru.md) | — |
| 0.16.1–0.16.3 | [0.17.0 · Истории и стикеры](docs/roadmap/0.17.0.ru.md) | — |
| 0.17.1–0.17.4 | [0.18.0 · Контакты, рекомендации и боты](docs/roadmap/0.18.0.ru.md) | — |
| 0.18.1–0.18.3 | [0.19.0 · Журнал звонков и медиапотоки](docs/roadmap/0.19.0.ru.md) | — |
| 0.19.1–0.19.4 | [0.20.0 · Восстановление и совместимость](docs/roadmap/0.20.0.ru.md) | — |
| 0.20.1–0.20.5 | [0.21.0 · Упоминания](docs/roadmap/0.21.0.ru.md) | — |
| 0.21.1–0.21.4 | [0.22.0 · Общие чаты](docs/roadmap/0.22.0.ru.md) | — |
| 0.22.1–0.22.5 | [0.23.0 · Статистика сообщений](docs/roadmap/0.23.0.ru.md) | — |
| 0.23.1–0.23.6 | [0.24.0 · Обновление ссылок на фото](docs/roadmap/0.24.0.ru.md) | — |
| 0.24.1–0.24.5 | [0.25.0 · Организации](docs/roadmap/0.25.0.ru.md) | — |
| 0.25.1–0.25.5 | [0.26.0 · Сведения о трансляциях](docs/roadmap/0.26.0.ru.md) | — |
| 0.26.1–0.26.3 | [0.27.0 · Баннеры](docs/roadmap/0.27.0.ru.md) | — |
| 0.27.1–0.27.4 | [0.28.0 · Настройки аккаунта](docs/roadmap/0.28.0.ru.md) | — |
| 0.28.1–0.28.3 | [0.29.0 · Геолокация · чтение и события](docs/roadmap/0.29.0.ru.md) | — |
| 0.29.1–0.29.4 | [0.30.0 · Геолокация · отправка и остановка](docs/roadmap/0.30.0.ru.md) | — |
| 0.30.1–0.30.6 | [0.31.0 · Мини-приложения](docs/roadmap/0.31.0.ru.md) | — |
| 0.31.1–0.31.5 | [0.32.0 · 2FA и безопасность аккаунта](docs/roadmap/0.32.0.ru.md) | — |
| 0.32.1–0.32.5 | [0.33.0 · Прокси-правила и WebSocket-транспорт](docs/roadmap/0.33.0.ru.md) | — |
| 0.33.1–0.33.5 | [0.34.0 · Сверка с rumax и Max+](docs/roadmap/0.34.0.ru.md) | — |
| 0.35.0 | [0.35.0 · Hardening протокола и безопасности](docs/roadmap/0.35.0.ru.md) | — |
| 0.36.0 | [0.36.0 · Группы, каналы, права и модерация](docs/roadmap/0.36.0.ru.md) | — |
| 0.37.0 | [0.37.0 · Полный цикл входа и профиля](docs/roadmap/0.37.0.ru.md) | — |
| 0.38.0 | [0.38.0 · Остаток опкодов и каталог версий](docs/roadmap/0.38.0.ru.md) | — |
| 0.39.0 | [0.39.0 · Боты и мини-приложения (нативный слой)](docs/roadmap/0.39.0.ru.md) | — |
| 0.40.0 | [0.40.0 · Сигнализация OK и входящие вызовы](docs/roadmap/0.40.0.ru.md) | — |
| 0.41.0 | [0.41.0 · Базы MAX 26.46.1, портативный `call-runtime` и TURN-over-proxy](docs/roadmap/0.41.0.ru.md) | — |
| 0.42.0 | [0.42.0 · Чисто-Rust медиа-конвейер](docs/roadmap/0.42.0.ru.md) | — |
| 0.43.0 | [0.43.0 · Дисковый LRU `MediaCache` и `ObjectStore`](docs/roadmap/0.43.0.ru.md) | — |
| 0.44.0 | [0.44.0 · Outbox v2 DAG и планировщик отправок](docs/roadmap/0.44.0.ru.md) | — |
| 0.45.0 | [0.45.0 · Состояние клиента, приватность и FTS5](docs/roadmap/0.45.0.ru.md) | — |
| 0.46.0 | [0.46.0 · Модульное хранилище и шифрование at-rest](docs/roadmap/0.46.0.ru.md) | — |
| 0.47.0 | [0.47.0 · Опциональный E2EE v2 (фича `e2ee`)](docs/roadmap/0.47.0.ru.md) | — |
| 0.48.0 | [0.48.0 · Тексты, парсеры, валидация и `EventKind`](docs/roadmap/0.48.0.ru.md) | — |
| 0.49.0 | [0.49.0 · Эргономика, потоки, перехватчики и мульти-аккаунт](docs/roadmap/0.49.0.ru.md) | — |
| 0.50.0 | [0.50.0 · Действия с комментариями](docs/roadmap/0.50.0.ru.md) | — |
| 0.34.1–0.34.6 | [1.0.0 · Стабильный публичный API](docs/roadmap/1.0.0.ru.md) | [1.0.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/1.0.0.ru.md) |

## Как принимаем изменения

Подтвердить дефект на закреплённом теге и сохранить минимальный тест. Проверить готовые теги до разработки исправления. Для новой версии описать изменения API, событий, хранилищ и миграций. После 1.0 исправления идут в PATCH, совместимые расширения в MINOR, несовместимые изменения публичного API в MAJOR.

## Если MAX изменился

Планируем ежедневно проверять публичные версии Mobile и Web и запускать офлайн-тесты через [MAX Watch](https://github.com/MaxRust-Labs/.github/issues/3). Сервер может измениться без обновления клиента. Перед релизом и после сообщений о сбоях проверяем работу с аккаунтом вручную. Данные аккаунта в CI не передаём.

Каждый подтверждённый сбой закрепляем регрессионным тестом. Срочное исправление получает ближайший свободный номер патча затронутого проекта. Сдвигаем плановые номера в обеих версиях документа и в задачах, переносим исправление в main. Теги не переиспользуем.
