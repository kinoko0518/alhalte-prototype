# Alhalte — Architecture Specification (v2)

**シーンを第一級概念**として扱うセルフホスト型 VTT（Virtual Tabletop）システム。
本文書は Alhalte v2 全体のアーキテクチャおよび詳細プロトコル仕様の正（Single Source of Truth）である。

## 全体構成

- **Shared (`carte`, `apporter`)**: サーバー・クライアント双方から静的リンクする共有基盤クレート群。
  - `carte`: ID 型、権限モデル、Manifest、Argenterie スキーマ（TOML leaf 規約・`room_meta`・`attachments`・Tabletop/Character パース＆差分）、OverwrapMap/タイムライン解決、Generast AST、MIME、`RestaurantConfig` を集約する。
  - `apporter`: 外部 VTT 取り込み（CCFOLIA キャラクター/部屋 ZIP/ログ変換・BLAKE3 アセット抽出・`frozen_roll` メタデータ・部屋ディレクトリ ZIP パック）および任意 CLI `apporter` を担う。
- **Restaurant**: `bistrot` と同じ入出力を持つ Alhalte サーバーサイド総体。公式実装は `crates/server/bistrot`（`alht` バイナリ、`cellar`・`banquette`・`maitre-d` を静的リンクし、統合 HTTP ルータと SPA 配信を担う）。
- **Cutlery**: ユーザーの手元で動くモジュール総体。
  - **Argenterie**: Svelte 5 + Noph UI（Material 3 Expressive）製の公式 Web UI。ロジックは 6 つのドメインストア（`roomSession`, `scenes`, `characters`, `tabletop`, `channels`, `ephemerals`）＋Lazy State Load で構成され、計算・スキーマ・出力は `orfevre.wasm` / `jargon.wasm` に委譲する。
  - **orfevre**: クライアント向け Rust / WASM ライブラリ（`cuisinier`, `hotesse`, `emporter`, `wasm`）。`carte`・`apporter` を静的リンクし、ブラウザ向けに同期／粗粒度 FFI（`serde-wasm-bindgen`）を提供する。
  - **Jargon**: Emscripten で WASM コンパイルされた C++ Luau VM 上で動く外部注入可能なミニ言語（Luau バイトコードキャッシュ＋バッチ実行 API `jargon_execute_batch` 対応）と、標準ライブラリ（`abcd`, `generast`）・公式 Jargon 群（`frozen_roll`, `coc6`, `coc7`, `emoklore`, `cccl`, `aozora`）。

## ディレクトリ構成

```text
crates/
  shared/
    carte/            # 共有基盤（ID / Auth / Manifest / Schema / Timeline / Generast / MIME / Config）
    apporter/         # 外部 VTT 変換・アセット抽出・部屋 ZIP パック + optional CLI `apporter`
  server/
    cellar/           # blake3 256bit CAS + SQLite ownerships + atomic write + GC
    banquette/        # 部屋単位 tokio タスク + 部屋別 SQLite（目的別垂直分割: room / manifest / channel / state+snapshot / sse / members / backup）
    maitre-d/         # 目的別垂直分割（account / session / room）+ Argon2id+pepper + banquette ライフサイクル管理（HTTP 非依存）
    bistrot/          # `alht` バイナリ（統合 HTTP ルータ / SPA 配信 / `alht serve` / `alht gbgc`）
  client/
    orfevre/          # クライアント解決・出力クレート（cuisinier / hotesse / emporter / wasm32-unknown-unknown）
jargon/               # 公式 Jargon の唯一の正本（Single Source of Truth）
  vm/                 # Emscripten C++ Luau VM（バイトコードキャッシュ + jargon_execute_batch + ホストバインディング）
  lib/                # abcd.luau, generast.luau
  official/           # frozen_roll.luau, coc6.luau, coc7.luau, emoklore.luau, cccl.luau, aozora.luau
web/
  alhalte-argenterie/ # Svelte 5 + Noph UI + Material You 抽出 + orfevre.wasm + jargon.wasm
    public/jargon/official -> ../../../../jargon/official (相対シンボリックリンク)
    src/components/Room/ # 部屋 UI（共通 + character/ log/ scene/ tabletop/ サブディレクトリ分割）
    src/lib/api/      # client / maitreD / cellar / banquette / index
    src/lib/stores/   # roomSession / scenes / characters / tabletop / channels / ephemerals (+ Lazy State Load)
```

---

## 共通データ型・規約

### ID 表現
`RoomId` 以外の ID はネットワーク／TOML／URL 上で小文字 16 進文字列（固定桁）で表現し、`RoomId` は 9 文字の無パディング URL-safe Base64（`[A-Za-z0-9_-]{9}`、上位 10bit ゼロパディング＋54bit エントロピ）で表現する。SQLite の `BLOB` 列にはいずれも生バイト列を格納する。

| 型 | ビット幅 | 文字列表現 | 構造 |
| --- | --- | --- | --- |
| `TinId` | 256 bit | 64 hex | `blake3::hash(bytes)` |
| `RoomId` | 64 bit | 9 Base64URL (`[A-Za-z0-9_-]{9}`) | 上位 10bit ゼロパディング + 54bit CSPRNG 乱数 |
| `UserId` / `SessionId` / `Entropy` | 128 bit | 32 hex | CSPRNG 乱数 |
| `ManifestId` | 32 bit | 8 hex | 部屋内連番（`0` = `/` ルートシーン） |
| `Address64`（channel / state / ephemeral） | 64 bit | 16 hex | `(manifest_id << 32) \| local_id` |
| `Head96`（channel message） | 96 bit | 24 hex | `(manifest_id << 64) \| (channel_id << 32) \| seq` |

### 権限モデル（r-auth / c-auth / postmask）
- **3bit rwo**: `read = 0b100 (4)`, `write = 0b010 (2)`, `ownership = 0b001 (1)`。表現上は 4bit パディング付き `0b0rwo` も許容する。
- **r-auth**: 部屋レベルの権限（manifest 0 の `[room.auth]`）。未ログインまたは未登録ユーザーには `default` を適用。
- **c-auth**: manifest・channel・state 個別の権限（各 `[*.auth]`）。未ログインまたは未登録ユーザーには `default` を適用。
- **room.postmask**: 全 c-auth に最後に適用される 8bit マスク。上位 4bit が OR マスク（下位 3bit が rwo）、下位 4bit が AND マスク（下位 3bit が rwo）。
  - 計算式: `effective_c_auth = ((c_auth | ((postmask >> 4) & 0b111)) & (postmask & 0b111)) & 0b111`
  - `r-auth` は `postmask` と無相関。
- **部屋作成時の manifest 0 初期値**:
  ```toml
  [room.auth]
  default = 0b0110
  "<room-master>" = 0b0111

  [room.postmask]
  default = 0b00001111
  "<room-master>" = 0b11111111
  ```

### 正規スキーマ規約（`carte::schema`）
- **State leaf 値（`states.value` / `snapshot.value`）**: 常に**正規の TOML 値リテラル**として格納・送受信する（文字列は `"..."`、数値は `42`/`3.14`、真偽値は `true`/`false`、配列は `["a", "b"]`、インラインテーブルは `{ label = "笑顔", icon = "..." }`）。クライアントからの `state/mutate` の `set` テーブルの各 TOML 値をサーバー側で `toml::Value::to_string()` で正規化して保存する。
- **メッセージ添付ファイル（`[[message.attachments]]`）**: パイプ区切り文字列ではなく構造化配列テーブルで格納する：
  ```toml
  [[message.attachments]]
  tin = "<64hex>"
  name = "handout.png"
  mime = "image/png"
  ```
- **ルームメタデータ（`room.room_meta`）**: 常に正規 TOML（`name = "..."`、任意で `thumbnail = "<tin_id>"`）で格納する。
- **メッセージ → HTML 生成経路（単一経路）**:
  1. **Generast AST → 本文 HTML**: `orfevre::cuisinier`（Rust）のみ。
  2. **ライブ UI（チャット欄・ノベルレイヤー）**: `MessageBody.svelte`（`.message-body` + `log-content.css`）のみ。
  3. **スタンドアロン HTML / TOML エクスポート**: `orfevre::emporter`（Rust）のみ。

### セッション・Cookie・CSRF
- Cookie 名: `alhalte_session=<32hex>; HttpOnly; SameSite=Lax; Path=/`（`Restaurant.toml` の `secure-cookie = true`（既定）時は `Secure` 付与）。
- `POST {base}/maitre-d/auth` 成功時に `Set-Cookie` を付与し、Rule Daemon 等の非ブラウザクライアント向けにレスポンスボディでも `session_id` を返却。`Authorization: Bearer <32hex>` も Cookie と並列受理する。
- CSRF 対策: 状態を変更する `POST` / `PUT` / `DELETE` リクエストは、`Content-Type` が `application/toml`・`application/octet-stream`・`application/zip` のいずれかであるか、`X-Alhalte-CSRF: 1` ヘッダを含むことを要求する。
- パスワードペッパー: 環境変数 `ALHALTE_PEPPER` を必須とし（Argon2id の `secret` パラメータに使用）、未設定時は起動を拒否（fail-closed）。

### コーディング規約
- Rust edition 2024、`#![forbid(unsafe_code)]`（WASM FFI 境界を除く）。
- 公開 API には rustdoc を記載し、エラーは `thiserror` で型付け。ライブラリコード内で `unwrap`/`expect`/`panic!` を使用しない。
- 日時処理には `jiff`、HTML エスケープには既存クレート（`html-escape` 等）を使用する。

---

## Restaurant 仕様

### `Restaurant.toml`
```toml
[restaurant]
listen = "127.0.0.1:8080"
data-dir = "/var/lib/alhalte"
web-root = "web/alhalte-argenterie/dist-app" # 任意: 指定時は SPA を配信
secure-cookie = true # ローカル HTTP 開発時のみ false

[cellar]
asset-policy = "public" # "public" | "private"
bindable-per-account = 1024 # MiB
inode-per-account = 2048
meta-size-limit = 4 # KiB

[maitre-d]
account-policy = "public" # "public" | "private"
room-policy = "public" # "public" | "private"
session-ttl-secs = 2592000 # 30 日
banquette-limit = 256
banquette-capacity = 4096
banquette-idle-timeout = 900 # 秒
import-zip-limit = 64 # MiB

[banquette]
backup-request-per-hour = 32

[banquette.manifest]
size-limit = 256 # KiB

[banquette.channel]
append-size-limit = 64 # KiB
channel-size-limit = 20480 # KiB
channel-limit = 1024

[banquette.state]
flush-duration = 15000 # ms
kv-limit = 1024
delta-size-limit = 16 # KiB
snapshot-limit = 8192
dirty-buffer = 32

[banquette.ephemeral]
payload-size-limit = 16 # KiB
```

### cellar（`crates/server/cellar`）
- 保存パス: `<data-dir>/cellar/tin/{xx}/{tin_id}`（`{xx}` は `tin_id` hex の先頭 2 文字）。
- SQLite DB: `<data-dir>/cellar/cellar.db`（WAL + `synchronous = FULL`）。
  ```sql
  CREATE TABLE IF NOT EXISTS ownerships (
      owner BLOB NOT NULL,
      tin_id BLOB NOT NULL,
      timestamp INTEGER NOT NULL,
      size INTEGER NOT NULL,
      meta TEXT NOT NULL DEFAULT '',
      PRIMARY KEY (owner, tin_id)
  );
  ```
- 書き込み順序: DB に当該 `tin_id` の束縛が既にあればファイル書き込みをスキップ（`meta` は `(owner, tin_id)` ごとに独立保持）。なければ `<data-dir>/cellar/{tin_id}.{random}.tmp` へ書き込んで `sync_all` → ターゲットへ atomic rename → 親ディレクトリ `sync_all` → DB 登録。存在確認の SSoT は常に DB。
- クォータ: アカウントごとに `SUM(size) <= bindable-per-account * 1024 * 1024` かつ `COUNT(*) <= inode-per-account`（既存所有の重複登録は増分 0）。超過時は `413` / `507`。
- エンドポイント（`crates/server/bistrot/src/router/cellar.rs`）:
  - `POST {base}/cellar/store` — 要認証、body = 生バイト列、任意ヘッダ `X-Alhalte-Meta`（Base64 エンコードされた UTF-8 TOML、上限 `meta-size-limit` KiB）→ `200 application/toml` (`tin_id`, `size`)
  - `PUT {base}/cellar/{hex}/meta` — 要認証・CSRF、body = UTF-8 TOML（上限 `meta-size-limit` KiB）→ `200`（未所有は `404`、不正 TOML・上限超過は `400`）
  - `DELETE {base}/cellar/{hex}/abandon` — 要認証 → `204`
  - `GET {base}/cellar/{hex}/download` — `asset-policy == "private"` なら要認証 → `200 application/octet-stream`（`filename` / `download` クエリ対応）
  - `GET {base}/cellar/list` — 要認証 → `200 application/toml` (`[[tins]] tin_id, timestamp, size, meta`)
  - `GET {base}/cellar/{hex}/claim` — `asset-policy == "private"` なら要認証 → `200`（存在） / `404`（不在）

### banquette（`crates/server/banquette`）
- 部屋ごとに `maitre-d` から起動される tokio タスク。部屋ごとに `<data-dir>/banquette/{room_id}.db` を作成（`PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL;`）。
- 技術層（`db.rs` / `actor.rs`）ではなく**目的・ドメイン別に垂直分割**する：
  - `room.rs`: 最小限のイベントループ・コマンドディスパッチ・SQLite 接続とスキーマ初期化・idle timeout。
  - `manifest.rs`: インメモリキャッシュ＋`manifests` テーブル永続化・権限・サイズ・越権検証。
    - `GET {base}/banquette/{room}/manifest/list`（`r-auth: read`）→ 読み取り権のある manifest 一覧（`[[manifests]] manifest_id, timestamp, body`）
    - `POST {base}/banquette/{room}/manifest/new`（`r-auth: write`）→ 新規 `manifest_id` 採番、作成者に `[meta.auth]` ownership (`0b111`) を付与して保存 → `201` (`manifest_id`)
    - `PUT {base}/banquette/{room}/manifest/{hex}/set`（`r-auth: write` + 対象 manifest の `c-auth: ownership`、ただし manifest 0 は `r-auth: ownership`）→ サイズ上限・形式・越権（manifest != 0 での `[room.*]`、manifest 0 で全 `r-auth` ownership 保持者が 0 人になる変更、存在しない ID）を検証し不正なら `400`。
  - `channel.rs`: 完全 append-only の `messages` 永続化・悲観的更新（DB commit 後に SSE notify）。
    - `POST {base}/banquette/{room}/channel/{hex}/append`（`r-auth: write`, `c-auth: write`）→ body = ペイロードバイト列、`append-size-limit`・`channel-size-limit`・`channel-limit` 検証、128bit `entropy` + UNIX タイムスタンプ付与 → `201` (`head`, `seq`, `timestamp`, `entropy`)
    - `GET {base}/banquette/{room}/channel/{hex}/catchup?after={seq}`（`r-auth: read`, `c-auth: read`）→ `seq > after` のメッセージ一覧（`[[messages]] head, seq, timestamp, entropy, account_id, payload`）
  - `state.rs`: インメモリ dirty バッファ（`Option<Vec<u8>>`）と `states` / `snapshot` 永続化を内包。`flush-duration` 経過・`dirty-buffer` 超過・snapshot 取得・他トランザクション fsync への piggyback・正常終了/SIGINT/SIGTERM 時に DB へ flush。起動時乱数 `incrn` (u64) + state 固有通し番号 `seq` (u64, 初期値 0、mutate ごとに +1)。
    - `GET {base}/banquette/{room}/state/{hex}/read`（`r-auth: read`, `c-auth: read`）→ `incrn`, `seq`, `entries`（正規 TOML 値リテラル）
    - `POST {base}/banquette/{room}/state/{hex}/mutate`（`r-auth: write`, `c-auth: write`）→ `set = { k = v }`, `delete = ["k"]`（`kv-limit`, `delta-size-limit` 検証、値は正規 TOML 値リテラルで保存）→ `incrn`, `seq` + SSE `state_delta` 配信
    - `POST {base}/banquette/{room}/state/{hex}/snapshot/take`（`r-auth: write`, `c-auth: read`）→ `keys = [...]`、対象 state を flush し直前 snapshot と完全一致すれば既存 `snap` を返却、異なれば新規 `snap` を即時保存（`snapshot-limit` 検証）
    - `POST {base}/banquette/{room}/state/{hex}/snapshot/get`（`r-auth: read`, `c-auth: read`）→ `snaps = [...]` → `[[snapshots]] snap, entries`
  - `ephemeral.rs`: manifest の `[[ephemeral]]` に紐づく非永続ブロードキャストプリミティブ（SQLite 書き込み・dirty バッファ操作ゼロ）。
    - `POST {base}/banquette/{room}/ephemeral/{hex}/send`（`r-auth: write`, `c-auth: write`）→ body = UTF-8 TOML（`payload-size-limit` KiB 上限・構文検証）→ `200` (`timestamp`) ＋ `c-auth: read` を持つ購読者へ SSE `ephemeral` イベント（`ephemeral`, `account_id`, `timestamp`, `payload`）を配信。
  - `members.rs`: `members` テーブル永続化と在室判定の正本。認証済みアクセス・ZIP インポート時の全チャンネル `account_id` を記録する。
    - `GET {base}/banquette/{room}/members`（`r-auth: read`）→ `[[members]] user_id, active`
  - `sse.rs`: `NotifyHub` と接続ごとの在室カウンタ管理（0→1 / 1→0 遷移で `member_presence` を発行し、`WeakUnboundedSender` 経由でアクター終了時に即時クローズ）。
    - `GET {base}/banquette/{room}/notify`（SSE）→ 接続クライアントに閲覧権のある `channel_head` / `state_delta` / `manifest_new` / `manifest_set` / `member_presence` を配信。
  - `backup.rs`: ZIP エクスポートとインポート。
    - `GET {base}/banquette/{room}/backup`（`r-auth: read`、1 時間あたり `backup-request-per-hour` 制限）→ 閲覧権限のある manifest・channel・state・snapshot（`snapshots/<16hex>.toml`）+ 閲覧可能なチャンネルに実際に出現した発言者のみの `account.toml` を無圧縮 ZIP (`Stored`) で返却。

### maitre-d（`crates/server/maitre-d`）
- HTTP / `axum` 非依存のドメインサービス。SQLite DB: `<data-dir>/maitre-d/maitre-d.db`（`accounts`, `session`, `room`）。
- 部屋タスク（`banquette`）のオンデマンド起動・`banquette-limit`・`banquette-capacity`・`banquette-idle-timeout` による scale-to-zero 管理、SIGINT/SIGTERM 時の全 `banquette` graceful shutdown。

### bistrot（`crates/server/bistrot`, バイナリ名 `alht`）
- 統合 HTTP ルータ（`src/router/{mod,maitre_d,cellar,banquette,spa}.rs`）を所有し、すべてのエンドポイントを公開する：
  - `maitre-d` エンドポイント: `GET /maitre-d/requirement`, `POST /maitre-d/register`, `POST /maitre-d/auth`, `GET /maitre-d/current`, `PUT /maitre-d/account`, `POST /maitre-d/logout`, `POST /maitre-d/new-room`, `POST /maitre-d/import-room`（任意ヘッダ `X-Alhalte-Room-Meta`）, `PUT /maitre-d/room/{room}/meta`, `GET /maitre-d/list`, `DELETE /maitre-d/room/{room}/delete`, `GET /maitre-d/user/{username}`, `POST /maitre-d/users`
  - `cellar` エンドポイント: `/cellar/*`
  - `banquette` エンドポイント: `/banquette/{room}/*`
  - SPA 配信: `web-root` 設定時は `GET /`・`GET /banquette/{room}`・`GET /banquette/{room}/` へ `index.html` を返し、静的アセットを配信。
- `alht serve [Restaurant.toml]`（既定 `./Restaurant.toml`、不在時は異常終了）
- `alht gbgc [Restaurant.toml]`:
  - `mtime` が 1 時間以上前かつ `ownerships` に束縛されていない `cellar/tin/{xx}/{tin_id}`（および古い `.tmp`）を削除。
  - 各部屋の `.db` について、どの `manifests` からも参照されていない `messages` / `states` / `snapshot` を削除。

---

## Cutlery 仕様

### orfevre（`crates/client/orfevre`）
`carte`・`apporter` を静的リンクし、Feature フラグ（`hotesse`, `cuisinier`, `emporter`, `wasm`）で選択コンパイル可能。
- `hotesse`: `scheme = "argenterie.scene"` の manifest と `parent`・初回メッセージ日時から Git log 相当の DAG レーン座標と接続関係（`metrograph.toml`）を算出。
- `cuisinier`: `Generast` 構文木（13 バリアント）→ HTML（`html-escape` 使用、RGBA `u32` を安全に CSS 色出力）および JSON 変換。
- `emporter`: スタンドアロン HTML 出力（Material You トークン・`log-content.css`・タブ・Base64 焼き込みアイコン・インタラクティブ シーンメトロ埋め込み）、正規 `[message]` TOML 出力、デフォルト部屋 ZIP 生成、バックアップ内アカウント検査/リマップ。
- `wasm`: `carte`（権限判定・TOML leaf 変換・`room_meta`・Tabletop/Character パース＆差分・OverwrapMap タイムライン・lock world 射影）・`apporter`（CCFOLIA 変換）・`orfevre`（HTML 描画・Metro DAG・スタンドアロン HTML/TOML/ZIP 出力）を `serde-wasm-bindgen` 経由で同期／粗粒度公開（`release-wasm` + `wasm-opt -Oz` ビルド）。

### Jargon（`jargon/`）
- **VM（`jargon/vm/`）**: Emscripten でビルドする C++ Luau VM（`jargon.wasm`）。
  - ビルトイン（`abcd`/`generast`）および各スクリプトソースの **Luau バイトコードキャッシュ** と、単一 VM インスタンスを使い回す **バッチ実行 API `_jargon_execute_batch`** を提供し、タイムライン初回読み込みを大幅に高速化する。
  - ホスト関数 `read(k)`（値 / 不在 / 権限拒否を区別）・`delta(k, v)`・`attribute(k, v)`・`random(a, b)`（サーバー付与 `entropy` + 任意 `pepper` からの決定論的 PRNG）・`me`/`here` の脱糖・無限ループ防止のステップ上限割り込みを提供。
- **実行モデル**:
  1. 送信前ドライラン／宣言で参照キーを特定し `state/snapshot/take` で `[message.lock.snap]`（64bit state アドレス → `snap`）を取得。
  2. `channel/append` で送信し、サーバー付与 `entropy` を受け取る。
  3. 送信者・閲覧者・エクスポーターの全員が `(content, lock, entropy)` を Jargon に通して `(Generast, attributes)` を決定論的に得る。送信者のみ蓄積された `delta` を `state/mutate` へ書き戻す。
- **Luau ライブラリ（`jargon/lib/`）**:
  - `abcd.luau`: `DiceAST` と `eval`, `evalf`, `evald`, `evalb`（整数・小数・ダイス・真理値）。
  - `generast.luau`: 13 バリアントのコンストラクタ（`Text`, `Bold`, `Italic`, `Size`, `TextColor`, `Ruby`, `Boten`, `Bosen`, `Indent`, `LowFlying`, `Wrap`, `Pill`, `Freeze`）。
- **公式 Jargon（`jargon/official/`）**: `frozen_roll.luau`, `coc6.luau`, `coc7.luau`, `emoklore.luau`, `cccl.luau`, `aozora.luau`（`web/alhalte-argenterie/public/jargon/official` から相対シンボリックリンク参照、`apporter` から `include_str!` 参照）。

### Argenterie（`web/alhalte-argenterie`）
- Svelte 5 + Noph UI（M3 Expressive）+ 背景画像からの Material You 動的カラー抽出（`@material/material-color-utilities`、直近テーマと最近訪れた部屋を `localStorage` キャッシュ）。
- **クライアント状態管理（`src/lib/stores/`）**:
  - 6 つのドメインストア（`roomSession`, `scenes`, `characters`, `tabletop`, `channels`, `ephemerals`）＋薄いファサード（`roomStore.svelte.ts`）。
  - **Lazy State Load**: 入室時はロビー `roomdata`・アクティブシーン `tabletop`・盤面配置キャラの `profile`/`status`・自分明示所有キャラの `profile` のみ取得。非アクティブシーン・テンプレート・盤面外の他人キャラ・`secret` は各 UI 表示時やシーン切替時にオンデマンド取得し、`manifest_set` SSE 時はキャッシュ済み state を再取得しない。
  - **インクリメンタルタイムラインキャッシュ**: `(head, entropy, content, locks, jargonPipeline)` 指紋で未計算・編集メッセージのみを単一 `executeJargonBatch` 呼び出しで評価し、新規発言時の計算量を $O(N) \to O(1)$ に削減。
  - **在室・入力中リアルタイム更新**: `member_presence` SSE でオンラインユーザー一覧を即時反映し、シーン／秘密タブの `[[ephemeral]]`（`argenterie.scene.ephemeral` / `argenterie.log.ephemeral.<ptr>`）経由で「〇〇が入力中…」インジケータをスロットル配信する。
- ルート: `/`（ホーム画面）、`/banquette/{room}`（部屋画面）。
- 部屋画面レイアウト:
  - フィールドパネル（初回自動フィット＋最小縮小 10%、パン・ズーム・ピンチ、パネル/駒の `contain` 表示、0.2s 間引き + tween、長押しメニュー）。
  - ノベルレイヤー（盤面の上・island の下、チャット欄と同一の `MessageBody.svelte` 経路で改行・リッチテキストを描画）。
  - 3 つの不透明ピル型 Floating Island:
    - 左上 **Character Island**（現シーン盤面に駒があるキャラをイニシアチブ降順表示、権限に応じた `??` / 読み取り専用 / stepper 付きステータス編集）＋下段の独立操作 island（`+` 新規作成・`貼り付け` ccfolia 駒取り込み・`キャラクター一覧`（「自分のキャラ」「すべてのキャラ」のフル幅 Segmented buttons 切替））
    - 右上 **Scene Island**（シーンメトロ Menu、BGM ポップオーバー、前景/背景ビジュアル ポップオーバー、テンプレート、アカウント）
    - 右下 **Tabletop Island**（`+`, `<` ログ開閉, `-` + 離れ小島のエンピツ）
  - ログパネル（横画面は右側パネル、縦画面は右引き出し＋スワイプ/戻る閉じ、初回オープン時に最下部へスクロール、単一横スクロール領域のローカル/グローバルタブ、`+` タブ作成、ヘッダーに統一シーンメトロ Menu（最大 12 行スクロール）、三点出力/共有メニュー、ユーザー単位の head シーン振り分けモーダル、単一枠の 2 状態入力欄（明示所有キャラ限定・盤面配置キャラ優先区切り表示・最大 12 行スクロール））。
