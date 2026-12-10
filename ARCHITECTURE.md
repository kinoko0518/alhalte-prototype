# Alhalte — Architecture Specification (v2)

**シーンを第一級概念**として扱うセルフホスト型 VTT（Virtual Tabletop）システム。
本文書は Alhalte v2 全体のアーキテクチャおよび詳細プロトコル仕様の正（Single Source of Truth）である。

## 全体構成

- **Restaurant**: `bistrot` と同じ入出力を持つ Alhalte サーバーサイド総体。公式実装は `bistrot`（`alht` バイナリ、`maitre-d`・`cellar`・`banquette` を静的リンク）。
- **Cutlery**: ユーザーの手元で動くモジュール総体。
  - **Argenterie**: Svelte 5 + Noph UI（Material 3 Expressive）製の公式 Web UI。
  - **orfevre**: Argenterie Scheme を解釈・キャッシュ・変換する Rust / WASM ライブラリ群（`carte`, `garcon`, `hotesse`, `cuisinier`, `exotique`, `emporter`）。
  - **Jargon**: Emscripten で WASM コンパイルされた C++ Luau VM 上で動く外部注入可能なミニ言語と、標準ライブラリ（`abcd`, `generast`）・公式 Jargon 群（`coc6`, `coc7`, `emoklore`, `cccl`, `aozora`）。

## ディレクトリ構成

```text
crates/
  alhalte-core/       # 共通 ID 型、rwo/postmask 権限モデル、manifest スキーマ、共通ワイヤ型
  alhalte-cellar/     # blake3 256bit CAS + SQLite ownerships + atomic write + GC
  alhalte-banquette/  # 部屋単位 tokio タスク + 部屋別 SQLite + manifest/channel/state/snapshot/SSE/backup
  alhalte-maitre-d/   # accounts/session/room SQLite + Argon2id+pepper + Cookie + banquette 管理 + HTTP ルータ
  alhalte-bistrot/    # `alht` バイナリ（`alht serve` / `alht gbgc` + Restaurant.toml + SPA 配信）
  orfevre/            # Argenterie Scheme 解決クレート（feature 分割 + wasm32-unknown-unknown）
jargon/
  vm/                 # Emscripten C++ Luau VM + ホストバインディング
  lib/                # abcd.luau, generast.luau
  official/           # coc6.luau, coc7.luau, emoklore.luau, cccl.luau, aozora.luau
web/
  alhalte-argenterie/ # Svelte 5 + Noph UI + Material You 抽出 + orfevre.wasm + jargon.wasm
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
| `Address64`（channel / state） | 64 bit | 16 hex | `(manifest_id << 32) \| local_id` |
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
```

### cellar（`crates/alhalte-cellar`）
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
- エンドポイント:
  - `POST {base}/cellar/store` — 要認証、body = 生バイト列、任意ヘッダ `X-Alhalte-Meta`（Base64 エンコードされた UTF-8 TOML、上限 `meta-size-limit` KiB）→ `200 application/toml` (`tin_id`, `size`)
  - `PUT {base}/cellar/{hex}/meta` — 要認証・CSRF、body = UTF-8 TOML（上限 `meta-size-limit` KiB）→ `200`（未所有は `404`、不正 TOML・上限超過は `400`）
  - `DELETE {base}/cellar/{hex}/abandon` — 要認証 → `204`
  - `GET {base}/cellar/{hex}/download` — `asset-policy == "private"` なら要認証 → `200 application/octet-stream`
  - `GET {base}/cellar/list` — 要認証 → `200 application/toml` (`[[tins]] tin_id, timestamp, size, meta`)
  - `GET {base}/cellar/{hex}/claim` — `asset-policy == "private"` なら要認証 → `200`（存在） / `404`（不在）

### banquette（`crates/alhalte-banquette`）
- 部屋ごとに `maitre-d` から起動される tokio タスク。部屋ごとに `<data-dir>/banquette/{room_id}.db` を作成（`PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL;`）。
- スキーマ: `manifests`, `messages`, `states`, `snapshot`（仕様通り）。
- **manifest**:
  - 常にインメモリキャッシュにロード。
  - `GET {base}/banquette/{room}/manifest/list`（`r-auth: read`）→ 読み取り権のある manifest 一覧（`[[manifests]] manifest_id, timestamp, body`）
  - `POST {base}/banquette/{room}/manifest/new`（`r-auth: write`）→ 新規 `manifest_id` 採番、作成者に `[meta.auth]` ownership (`0b111`) を付与して保存 → `201` (`manifest_id`)
  - `PUT {base}/banquette/{room}/manifest/{hex}/set`（`r-auth: write` + 対象 manifest の `c-auth: ownership`、ただし manifest 0 は `r-auth: ownership`）→ サイズ上限・形式・越権（manifest != 0 での `[room.*]`、manifest 0 で全 `r-auth` ownership 保持者が 0 人になる変更、存在しない ID）を検証し不正なら `400`。
- **channel**:
  - 完全 append-only。悲観的更新（DB commit 後に SSE notify）。
  - `POST {base}/banquette/{room}/channel/{hex}/append`（`r-auth: write`, `c-auth: write`）→ body = ペイロードバイト列、`append-size-limit`・`channel-size-limit`・`channel-limit` 検証、128bit `entropy` + UNIX タイムスタンプ付与 → `201` (`head`, `seq`, `timestamp`, `entropy`)
  - `GET {base}/banquette/{room}/channel/{hex}/catchup?after={seq}`（`r-auth: read`, `c-auth: read`）→ `seq > after` のメッセージ一覧（`[[messages]] head, seq, timestamp, entropy, account_id, payload`）
- **state**:
  - インメモリ dirty バッファ（`Option<Vec<u8>>` で更新と削除を保持）。`flush-duration` 経過・`dirty-buffer` 超過・snapshot 取得・他トランザクション fsync への piggyback・正常終了/SIGINT/SIGTERM 時に DB へ flush。
  - 起動時乱数 `incrn` (u64) + state 固有通し番号 `seq` (u64, 初期値 0、mutate ごとに +1)。
  - `GET {base}/banquette/{room}/state/{hex}/read`（`r-auth: read`, `c-auth: read`）→ `incrn`, `seq`, `entries`
  - `POST {base}/banquette/{room}/state/{hex}/mutate`（`r-auth: write`, `c-auth: write`）→ `set = { k = v }`, `delete = ["k"]`（`kv-limit`, `delta-size-limit` 検証）→ `incrn`, `seq` + SSE `state_delta` 配信
  - `POST {base}/banquette/{room}/state/{hex}/snapshot/take`（`r-auth: write`, `c-auth: read`）→ `keys = [...]`、対象 state を flush し直前 snapshot と完全一致すれば既存 `snap` を返却、異なれば新規 `snap` を即時保存（`snapshot-limit` 検証）
  - `POST {base}/banquette/{room}/state/{hex}/snapshot/get`（`r-auth: read`, `c-auth: read`）→ `snaps = [...]` → `[[snapshots]] snap, entries`
- **その他**:
  - `GET {base}/banquette/{room}/backup`（`r-auth: read`、1 時間あたり `backup-request-per-hour` 制限）→ 閲覧権限のある manifest・channel・state・snapshot（`snapshots/<16hex>.toml`）+ 発言アカウント対応 `account.toml` を無圧縮 ZIP (`Stored`) で返却。
  - `GET {base}/banquette/{room}/notify`（SSE）→ 接続クライアントに閲覧権のある `channel_head` / `state_delta` / `manifest_new` / `manifest_set` を配信。

### maitre-d（`crates/alhalte-maitre-d`）
- SQLite DB: `<data-dir>/maitre-d/maitre-d.db`（`accounts`, `session`, `room`）。
- 部屋タスク（`banquette`）のオンデマンド起動・`banquette-limit`・`banquette-capacity`・`banquette-idle-timeout` による scale-to-zero 管理、SIGINT/SIGTERM 時の全 `banquette` graceful shutdown。
- エンドポイント:
  - `GET {base}/maitre-d/requirement`（`account-policy == "private"` なら `403`）
  - `POST {base}/maitre-d/register`（`account-policy == "private"` なら `403`。`icon` base64 がある場合は自動デコードし `cellar` にユーザー名義で束縛）
  - `POST {base}/maitre-d/auth`（Argon2id + `ALHALTE_PEPPER` 検証、`Set-Cookie` + TOML 返却）
  - `GET {base}/maitre-d/current`
  - `PUT {base}/maitre-d/account`（要認証・CSRF。`dispname`・`icon` 更新、`icon` に base64 指定時は `cellar` に束縛、空文字 `""` 指定時はアイコン解除、`CurrentResponse` を返却）
  - `POST {base}/maitre-d/logout`
  - `POST {base}/maitre-d/new-room`（`room-policy == "private"` なら `403`。`room` 登録 + manifest 0 初期作成）
  - `POST {base}/maitre-d/import-room`（`room-policy == "private"` なら `403`、`import-zip-limit`・`banquette-capacity` 検証。任意ヘッダ `X-Alhalte-Room-Meta`（Base64 エンコードされた UTF-8 ルームメタデータ／部屋名）を受理し、manifest 0 が作成者に `ownership` を付与している Stored / Deflate ルーム ZIP を単一 SQLite トランザクションで取り込み、`201 application/toml` で `room_id` を返却）
  - `GET {base}/maitre-d/list`
  - `DELETE {base}/maitre-d/room/{room}/delete`（要認証・CSRF・オーナー限定: `room` レコード削除・稼働中 `banquette` アクター停止・部屋 SQLite ファイル削除を行い `204 No Content` を返却）
  - `GET {base}/maitre-d/user/{username}`（要認証）
  - `POST {base}/maitre-d/users`（公開プロフィール一括解決）

### bistrot（`crates/alhalte-bistrot`, バイナリ名 `alht`）
- `alht serve [Restaurant.toml]`（既定 `./Restaurant.toml`、不在時は異常終了）:
  - API ルート（`/maitre-d/*`, `/cellar/*`, `/banquette/{room}/*`）に加え、`web-root` 設定時は `GET /`（ホーム画面）・`GET /banquette/{room}`・`GET /banquette/{room}/`（部屋画面）へ `index.html` を返し、静的アセットも配信する。
- `alht gbgc [Restaurant.toml]`:
  - `mtime` が 1 時間以上前かつ `ownerships` に束縛されていない `cellar/tin/{xx}/{tin_id}`（および古い `.tmp`）を削除。
  - 各部屋の `.db` について、どの `manifests` からも参照されていない `messages` / `states` / `snapshot` を削除。

---

## Cutlery 仕様

### orfevre（`crates/orfevre`）
Feature フラグ（`carte`, `garcon`, `hotesse`, `cuisinier`, `exotique`, `emporter`, `wasm`）で選択コンパイル可能。
- `carte`: binding 定数（`argenterie.scene.tabletop`, `argenterie.scene.log.<tab>`, `argenterie.lobby.roomdata`, `argenterie.lobby.log.<tab>`, `argenterie.character.{profile,status,secret}`）と共通型・TOML 末端キー平坦化/復元。
- `garcon`:
  - channel キャッシュ（ローカル head 矛盾時の `.conflict-<hex>` 退避、メタデータ + lock 結合、OverwrapMap による Edit/Delete/Insert 解決と投稿者/ownership 権限チェック、`\n\n` 区切り出力）。
  - state キャッシュ（`incrn` / `seq` 検証、不連続時のキャッシュ破棄 + `read` 中の差分バッファリングと最大 `seq` 適用）。
- `hotesse`: `scheme = "argenterie.scene"` の manifest と `parent`・初回メッセージ日時から Git log 相当の DAG レーン座標と接続関係（`metrograph.toml`）を算出。
- `cuisinier`: `Generast` 構文木（13 バリアント）→ HTML（`html-escape` 使用、RGBA `u32` を安全に CSS 色出力）および JSON 変換。
- `exotique`: ccfolia 駒 JSON → Alhalte TOML 変換、ccfolia 部屋 ZIP → テンプレート変換。
- `emporter`: シーン / 全体の TOML 出力・スタンドアロン HTML 出力（タブ・キャラクターアイコン・シーンメトロ埋め込み）、デフォルト部屋 ZIP 生成およびバックアップ内アカウント検査/リマップ。

### Jargon（`jargon/`）
- **VM（`jargon/vm/`）**: Emscripten でビルドする C++ Luau VM（`jargon.wasm`）。ホスト関数 `read(k)`（値 / 不在 / 権限拒否を区別）・`delta(k, v)`・`attribute(k, v)`・`random(a, b)`（サーバー付与 `entropy` + 任意 `pepper` からの決定論的 PRNG）・`me`/`here` の脱糖を提供。
- **実行モデル**:
  1. 送信前ドライラン／宣言で参照キーを特定し `state/snapshot/take` で `[message.lock.snap]`（64bit state アドレス → `snap`）を取得。
  2. `channel/append` で送信し、サーバー付与 `entropy` を受け取る。
  3. 送信者・閲覧者・エクスポーターの全員が `(content, lock, entropy)` を Jargon に通して `(Generast, attributes)` を決定論的に得る。送信者のみ蓄積された `delta` を `state/mutate` へ書き戻す。
- **Luau ライブラリ（`jargon/lib/`）**:
  - `abcd.luau`: `DiceAST` と `eval`, `evalf`, `evald`, `evalb`（整数・小数・ダイス・真理値）。
  - `generast.luau`: 13 バリアントのコンストラクタ（`Text`, `Bold`, `Italic`, `Size`, `TextColor`, `Ruby`, `Boten`, `Bosen`, `Indent`, `LowFlying`, `Wrap`, `Pill`, `Freeze`）。
- **公式 Jargon（`jargon/official/`）**: `coc6.luau`, `coc7.luau`, `emoklore.luau`, `cccl.luau`, `aozora.luau`（`｜...《...》` / 漢字`《...》` ルビ、`《《...》》` 傍点の簡易実装）。

### Argenterie（`web/alhalte-argenterie`）
- Svelte 5 + Noph UI（M3 Expressive）+ 背景画像からの Material You 動的カラー抽出（`@material/material-color-utilities`）。
- ルート: `/`（ホーム画面）、`/banquette/{room}`（部屋画面）。
- 部屋画面レイアウト:
  - フィールドパネル（パン・ズーム・ピンチ、パネル/駒の `contain` 表示、0.2s 間引き + tween、長押しメニュー）。盤面に駒（`pieces.*`）が置かれているキャラクターがそのシーンに表示される。
  - ノベルレイヤー（盤面の上・island の下）。表示中は盤面操作 island がノベル枠の上辺へ追従。
  - 3 つの不透明ピル型 Floating Island:
    - 左上 **Character Island**（現シーン盤面に駒があるキャラをイニシアチブ降順表示、権限に応じた `??` / 読み取り専用 / stepper 付きステータス編集）＋下段の独立操作 island（`+` 新規作成・`貼り付け` ccfolia 駒取り込み・`全キャラクター一覧`）
    - 右上 **Scene Island**（シーン名・部屋設定、シーンメトロ Menu、BGM、画像ボタン即アセット選択、アカウント）
    - 右下 **Tabletop Island**（`+`, `<` ログ開閉, `-` + 離れ小島のエンピツ）
  - ログパネル（横画面は右側パネル、縦画面は右引き出し＋スワイプ/戻る閉じ、単一横スクロール領域のローカル/グローバルタブ、`+` タブ作成、ヘッダーに統一シーンメトロ Menu、三点出力/共有メニュー、ユーザー単位の head シーン振り分けモーダル（`argenterie.meta.users.<user-id> = true`・秘匿シーン権限付与・所有駒の自動コピー）、単一枠の 2 状態入力欄）。
