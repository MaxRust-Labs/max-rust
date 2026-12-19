# Media, Stickers & External Process Rules (`media.md`)

**Applies to:** `crates/max-client/src/api/media.rs`, `crates/max-client/src/api/stickers.rs`.

## Module Surface & Feature Gates

`max-client` splits media functionality across **three** compile-time configurations:
1. **No media features** (`--no-default-features` or `default`): signaling-only helpers on `MediaApi` (`request_photo_upload`, `request_file_upload`, `request_video_upload`, `file_download_url`, `video_urls`, `audio_url`), pure helpers `compute_wave(pcm_samples, bars)`, `compute_thumbhash_preview(rgba, w, h)`, and `StickersApi` / `decode_lottie_bytes`.
2. **`feature = "media"`** (`dep:reqwest` with `rustls-tls` + `multipart`, `dep:bytes`): HTTP upload/download (`upload_photo_bytes`, `upload_file_bytes`, `upload_video_bytes`, `upload_and_send_photo`, `upload_and_send_file`, `send_voice`, `send_video_circle`, `download_url_to_bytes`, `UploadRetryPolicy`).
3. **`feature = "media-encode"`** (`tokio/process`): FFmpeg transcoding (`encode_voice_opus` -> `EncodedVoice`, `encode_video_circle_mp4` -> `EncodedVideoCircle`, `send_encoded_voice`, `send_encoded_video_circle`). Note: `media-encode` requires an external `ffmpeg` binary at runtime.

## Hard Rules

### 1. Memory & Buffer Bounds (`F01` / `B09`)
- Existing byte-oriented APIs (`upload_*_bytes`, `download_url_to_bytes`) load full payloads into `Vec<u8>`. Keep their signatures backward-compatible unless the owner explicitly approves a breaking API change.
- New streaming upload/download APIs must bound in-memory buffer size, enforce a configurable/explicit transfer limit, and return a typed `ClientError` when exceeded — never grow a `Vec<u8>` unboundedly for 10 MB / 100 MB transfers.
- Verify peak RSS and open file descriptors stay bounded on large and slow-consumer transfers.

### 2. Cancellation, FFmpeg Child Processes & Temp-File Cleanup (`F04` / `V02` / `V03`)
- Cancelling a transfer (at 10%, 50%, or 90%) or aborting an FFmpeg encode must:
  - terminate/reap the spawned `ffmpeg` child process (never leave orphan processes);
  - remove all temporary files created for transcoding on both error and cancellation/drop paths;
  - keep reported progress monotonic within a single transfer.
- Distinguish cancellation *before* server confirmation (no phantom sent message) from cancellation *after* upload finishes (ambiguous outcome — reconcile before retrying).

### 3. Failure Atomicity (No Phantom Sends, Bounded Retries)
- **Photos / files / voice / video circles (`F02`, `V01`):** Validate inputs (non-empty valid audio, duration, waveform) **before** upload/send. If HTTP upload or transcoding fails, do NOT call message `send` and do NOT insert a sent message into cache/SQLite.
- **Expired video URLs (`F03`):** Refresh/select a viable quality or return a clear error; strictly bound retry count via `UploadRetryPolicy` (no infinite loops).
- **Albums (`F05`):** Partial failure of one attachment must not duplicate already-published items; check outcome before retrying ambiguous sends.

### 4. Corrupt Media & Stickers (`V04`)
- Missing sticker resources, corrupt Lottie payloads (`decode_lottie_bytes`), or malformed video/audio files must return explicit `Err(...)` without panicking.
- Healthy items in a sticker set must remain readable even when another asset in the same set is missing or corrupt.

### 5. Feature-Matrix Compilation
Every edit to `media.rs` or `stickers.rs` must keep all four feature combinations compiling:
1. `--no-default-features` (no `media`, no `media-encode`)
2. `--no-default-features --features media` (without FFmpeg)
3. `--no-default-features --features media-encode` (without `reqwest`)
4. `--features sqlite,media,media-encode,proxy,e2ee` (full stack with FFmpeg)

```bash
cargo check --locked -p max-client --no-default-features
cargo check --locked -p max-client --no-default-features --features media
cargo check --locked -p max-client --no-default-features --features media-encode
cargo test --locked -p max-client --features sqlite,media,media-encode,proxy,e2ee
```
*(In `media.rs`, also note `baseline.json` forbids adding new production `.unwrap()`, `.expect()`, `panic!()`, or `let _ =`.)*
