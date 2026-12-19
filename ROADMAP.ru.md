[English](ROADMAP.md) · [Русский](ROADMAP.ru.md) · [Все планы](https://github.com/MaxRust-Labs/.github/blob/main/ROADMAP.ru.md) · [0.2.0 · архив](https://github.com/MaxRust-Labs/max-rust/milestone/1)

# MaxRust · План до 1.0.0

Самостоятельная библиотека мобильного протокола MAX для Rust. MaxGram и MaxCLI используют её напрямую. Версия официального MAX, тег SDK и версии приложений меняются независимо.

**[v0.10.0](CHANGELOG.md)** · [0.2.0](docs/sdk-0.2.md) · [MaxGram](https://github.com/MaxRust-Labs/max-android/blob/main/ROADMAP.ru.md)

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
| 0.13.1–0.13.6 | [1.0.0 · Стабильный публичный API](docs/roadmap/1.0.0.ru.md) | [1.0.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/1.0.0.ru.md) |

## Как принимаем изменения

Подтвердить дефект на закреплённом теге и сохранить минимальный тест. Проверить готовые теги до разработки исправления. Для новой версии описать изменения API, событий, хранилищ и миграций. После 1.0 исправления идут в PATCH, совместимые расширения в MINOR, несовместимые изменения публичного API в MAJOR.

## Если MAX изменился

Планируем ежедневно проверять публичные версии Mobile и Web и запускать офлайн-тесты через [MAX Watch](https://github.com/MaxRust-Labs/.github/issues/3). Сервер может измениться без обновления клиента. Перед релизом и после сообщений о сбоях проверяем работу с аккаунтом вручную. Данные аккаунта в CI не передаём.

Каждый подтверждённый сбой закрепляем регрессионным тестом. Срочное исправление получает ближайший свободный номер патча затронутого проекта. Сдвигаем плановые номера в обеих версиях документа и в задачах, переносим исправление в main. Теги не переиспользуем.
