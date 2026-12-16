# MAX 26.45.0 в MaxRust

Новые сессии используют сборку 6960. При загрузке сессий 26.43.0, 26.44.0 и 26.44.1 стандартный клиент обновляет версию и номер сборки в хранилище. При явном выборе APK или параметров integrity автоматическая миграция отключена.

## Истории

Для получения историй пользователей, чатов и каналов используйте типизированного владельца. В примерах предполагается, что клиент уже подключён, а идентификаторы и медиа переданы вызывающим кодом.

```rust
use max_client::max_proto::payload::{StoryOwner, StoryOwnerKind, StoryReaction};

let owner = StoryOwner { owner_id: channel_id, kind: StoryOwnerKind::CHANNEL };
let response = client.stories().get_by_owners(vec![owner]).await?;
for peer in response.peer_stories {
    for story in peer.stories {
        for layer in story.clickable_layers() {
            println!("{}", layer.clickable_link.url);
        }
    }
}
```

Метод `get_for_owner(owner, story_ids)` запрашивает конкретные истории. Для отметки просмотра используйте `mark_viewed_for_owner(owner, story_id)`. Метод `react_for_owner(owner, story_id, reaction)` принимает `Some(StoryReaction::emoji("👍"))`, `Some(StoryReaction::sticker(id))` или `None` для снятия реакции.

Для публикации используйте `send_batch` даже с одной историей. Передайте числовую маску настроек приватности и карту MessagePack с данными загруженного медиа. В запросе 26.45.0 нет поля выбора автора.

```rust
use max_client::max_proto::payload::{StoryCoordinates, StoryDraft, StoryLayer, StoryTtl};

let coordinates = StoryCoordinates { x: 0.5, y: 0.5, w: 0.4, h: 0.2, rotation: 0.0 };
let draft = StoryDraft {
    cid,
    settings: privacy_mask,
    media,
    expiration: StoryTtl::from_option(2),
    layers: vec![StoryLayer::sticker_post(post_url, coordinates, stickerpost_enabled)],
    blacklist_ids: vec![],
};
let published = client.stories().send_batch(vec![draft]).await?;
```

Индексы `stories-default-ttl-options` от 0 до 3 соответствуют 6, 12, 24 и 48 часам. При неизвестном индексе используется 24 часа. Если флаг `stories-stickerpost-layer` выключен, передайте `false` для отправки слоя LINK.

## Поиск и реакции

```rust
let limits = max_client::SearchLimits::default();
let local_preview = limits.local(&local_results, false);
let page = client.chats().search_public_section(query, limits, true, None).await?;
let reactions = client.messages().get_reactions(chat_id, None, visible_ids).await?;
```

По умолчанию в локальной подборке остаются 3 записи, в глобальной 5 или 20 в зависимости от раскрытия. Для комментариев передайте `Some(post_id)` вторым аргументом `get_reactions`. Пустой список идентификаторов не вызывает сетевой запрос.

## Повтор загрузки

С функцией Cargo `media` можно передать конфигурацию `upload-retry-with-new-url` через `serde_json::from_str::<max_client::UploadRetryPolicy>`. Правило действует только на созданный объект MediaApi. По умолчанию повторы выключены.

```rust
let policy = serde_json::from_str::<max_client::UploadRetryPolicy>(config_json)?;
let media = client.media().with_upload_retry(policy);
let (file_id, token) = media.upload_file_bytes(filename, bytes).await?;
```

При включённом `enabled` клиент один раз запрашивает новый URL для фото, видео или файла, если HTTP-ошибка входит в список `http` или числовое поле `code` JSON-ответа входит в список `response`. Списки кодов задаёт вызывающая сторона.
