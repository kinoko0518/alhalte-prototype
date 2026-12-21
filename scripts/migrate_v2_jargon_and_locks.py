#!/usr/bin/env python3
"""One-off migration script for Alhalte v2 data directories (/var/lib/alhalte).

Migrates an existing stopped Alhalte server data directory to the canonical v2.1 schema:
  1. Stores all bundled official Jargon `.luau` scripts into `cellar` (CAS files +
     `cellar/cellar.db` ownerships under each room owner) with BLAKE3 `tin_id`s.
  2. Rewrites `argenterie.lobby.roomdata` `extensions` entries from legacy preset IDs
     (e.g. `"coc6"`, `"cccl"`, `"aozora"`) to canonical 64-hex `tin_id`s.
  3. Backfills historical channel messages (`op` != edit/delete) with:
     - `speaker` (character name -> account dispname/username -> "Anonymous")
     - `icon` (character emotion/icon/picture -> account icon -> "")
     - `picture` (character emotion/picture/icon -> "")
     - `[message.lock].extensions` (room's migrated `tin_id` list)

Usage (STOP `alhalte.service` BEFORE RUNNING WITH `--apply`):
  python3 scripts/migrate_v2_jargon_and_locks.py --data-dir /var/lib/alhalte --dry-run
  python3 scripts/migrate_v2_jargon_and_locks.py --data-dir /var/lib/alhalte --apply
"""

from __future__ import annotations

import argparse
import os
import secrets
import sqlite3
import struct
import sys
import time
import tomllib
from pathlib import Path
from typing import Any

OFFICIAL_IDS = ("frozen_roll", "coc6", "coc7", "emoklore", "cccl", "aozora")
DEFAULT_OFFICIAL_IDS = ("coc6", "cccl", "aozora")

# =============================================================================
# Minimal self-contained BLAKE3 (32-byte digest) — zero external dependencies
# =============================================================================

_IV = (
    0x6A09E667,
    0xBB67AE85,
    0x3C6EF372,
    0xA54FF53A,
    0x510E527F,
    0x9B05688C,
    0x1F83D9AB,
    0x5BE0CD19,
)
_MSG_PERM = (2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8)
_CHUNK_START = 1 << 0
_CHUNK_END = 1 << 1
_PARENT = 1 << 2
_ROOT = 1 << 3
_MASK32 = 0xFFFFFFFF


def _rotr32(x: int, n: int) -> int:
    return ((x >> n) | (x << (32 - n))) & _MASK32


def _g(s: list[int], a: int, b: int, c: int, d: int, mx: int, my: int) -> None:
    s[a] = (s[a] + s[b] + mx) & _MASK32
    s[d] = _rotr32(s[d] ^ s[a], 16)
    s[c] = (s[c] + s[d]) & _MASK32
    s[b] = _rotr32(s[b] ^ s[c], 12)
    s[a] = (s[a] + s[b] + my) & _MASK32
    s[d] = _rotr32(s[d] ^ s[a], 8)
    s[c] = (s[c] + s[d]) & _MASK32
    s[b] = _rotr32(s[b] ^ s[c], 7)


def _compress(cv: tuple[int, ...], block_words: list[int], counter: int, block_len: int, flags: int) -> list[int]:
    s = [
        cv[0], cv[1], cv[2], cv[3], cv[4], cv[5], cv[6], cv[7],
        _IV[0], _IV[1], _IV[2], _IV[3],
        counter & _MASK32, (counter >> 32) & _MASK32, block_len, flags,
    ]
    m = list(block_words)
    for r in range(7):
        _g(s, 0, 4, 8, 12, m[0], m[1])
        _g(s, 1, 5, 9, 13, m[2], m[3])
        _g(s, 2, 6, 10, 14, m[4], m[5])
        _g(s, 3, 7, 11, 15, m[6], m[7])
        _g(s, 0, 5, 10, 15, m[8], m[9])
        _g(s, 1, 6, 11, 12, m[10], m[11])
        _g(s, 2, 7, 8, 13, m[12], m[13])
        _g(s, 3, 4, 9, 14, m[14], m[15])
        if r < 6:
            m = [m[i] for i in _MSG_PERM]
    for i in range(8):
        s[i] ^= s[i + 8]
        s[i + 8] ^= cv[i]
    return s


def blake3_hash(data: bytes) -> bytes:
    """Computes the 32-byte BLAKE3 digest of `data`."""
    try:
        import blake3  # type: ignore[import-not-found]
        return blake3.blake3(data).digest()
    except ImportError:
        pass

    def chunk_output(chunk: bytes, chunk_counter: int) -> tuple[tuple[int, ...], list[int], int, int, int]:
        cv = _IV
        if not chunk:
            return (cv, [0] * 16, chunk_counter, 0, _CHUNK_START | _CHUNK_END)
        pos = 0
        n = len(chunk)
        block_idx = 0
        while True:
            blk = chunk[pos : pos + 64]
            is_last = pos + 64 >= n
            padded = blk + b"\x00" * (64 - len(blk))
            words = list(struct.unpack("<16I", padded))
            flags = 0
            if block_idx == 0:
                flags |= _CHUNK_START
            if is_last:
                flags |= _CHUNK_END
                return (cv, words, chunk_counter, len(blk), flags)
            cv = tuple(_compress(cv, words, chunk_counter, 64, flags)[:8])
            pos += 64
            block_idx += 1

    def parent_output(left_cv: tuple[int, ...], right_cv: tuple[int, ...]) -> tuple[tuple[int, ...], list[int], int, int, int]:
        return (_IV, list(left_cv) + list(right_cv), 0, 64, _PARENT)

    def output_cv(out: tuple[tuple[int, ...], list[int], int, int, int]) -> tuple[int, ...]:
        return tuple(_compress(*out)[:8])

    if len(data) <= 1024:
        cv, words, ctr, blen, flags = chunk_output(data, 0)
        root_words = _compress(cv, words, ctr, blen, flags | _ROOT)[:8]
        return struct.pack("<8I", *root_words)

    cv_stack: list[tuple[int, ...]] = []
    chunk_counter = 0
    pos = 0
    total = len(data)
    last_out = None
    while pos < total:
        chunk = data[pos : pos + 1024]
        pos += 1024
        out = chunk_output(chunk, chunk_counter)
        if pos >= total:
            last_out = out
            break
        new_cv = output_cv(out)
        total_chunks = chunk_counter + 1
        while (total_chunks & 1) == 0:
            new_cv = output_cv(parent_output(cv_stack.pop(), new_cv))
            total_chunks >>= 1
        cv_stack.append(new_cv)
        chunk_counter += 1

    assert last_out is not None
    cur_out = last_out
    while cv_stack:
        cur_out = parent_output(cv_stack.pop(), output_cv(cur_out))
    cv, words, ctr, blen, flags = cur_out
    root_words = _compress(cv, words, ctr, blen, flags | _ROOT)[:8]
    return struct.pack("<8I", *root_words)


# =============================================================================
# TOML serializer (minimal canonical formatter matching `smol-toml` / `toml`)
# =============================================================================

def _toml_escape_str(s: str) -> str:
    out = ['"']
    for ch in s:
        if ch == "\\":
            out.append("\\\\")
        elif ch == '"':
            out.append('\\"')
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\r":
            out.append("\\r")
        elif ch == "\t":
            out.append("\\t")
        elif ord(ch) < 0x20:
            out.append(f"\\u{ord(ch):04x}")
        else:
            out.append(ch)
    out.append('"')
    return "".join(out)


def _toml_key(k: str) -> str:
    if k and all(c.isalnum() or c in "-_" for c in k):
        return k
    return _toml_escape_str(k)


def _toml_value(v: Any) -> str:
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, float):
        return repr(v)
    if isinstance(v, str):
        return _toml_escape_str(v)
    if isinstance(v, list):
        return "[" + ", ".join(_toml_value(x) for x in v) + "]"
    if isinstance(v, dict):
        items = ", ".join(f"{_toml_key(k)} = {_toml_value(val)}" for k, val in v.items())
        return "{ " + items + " }"
    return _toml_escape_str(str(v))


def serialize_message_doc(msg: dict[str, Any]) -> str:
    lines = ["[message]"]
    scalar_order = ("op", "target", "content", "speaker", "character_id", "icon", "picture", "emotion", "reply_to", "staging")
    seen = set()
    for k in scalar_order:
        if k in msg and not isinstance(msg[k], (dict, list)):
            lines.append(f"{_toml_key(k)} = {_toml_value(msg[k])}")
            seen.add(k)
    for k, v in msg.items():
        if k in seen or k in ("attachments", "lock"):
            continue
        if not isinstance(v, (dict, list)):
            lines.append(f"{_toml_key(k)} = {_toml_value(v)}")
    if isinstance(msg.get("attachments"), list):
        for att in msg["attachments"]:
            if isinstance(att, dict):
                lines.append("")
                lines.append("[[message.attachments]]")
                for ak, av in att.items():
                    lines.append(f"{_toml_key(ak)} = {_toml_value(av)}")
    if isinstance(msg.get("lock"), dict):
        lock = msg["lock"]
        lines.append("")
        lines.append("[message.lock]")
        if "extensions" in lock and isinstance(lock["extensions"], list):
            lines.append(f"extensions = {_toml_value(lock['extensions'])}")
        for lk, lv in lock.items():
            if lk in ("extensions", "snap"):
                continue
            lines.append(f"{_toml_key(lk)} = {_toml_value(lv)}")
        if isinstance(lock.get("snap"), dict) and lock["snap"]:
            lines.append("")
            lines.append("[message.lock.snap]")
            for sk, sv in lock["snap"].items():
                lines.append(f"{_toml_key(sk)} = {_toml_value(sv)}")
    return "\n".join(lines) + "\n"


def parse_leaf(raw: str | None) -> Any:
    if not raw or not raw.strip():
        return None
    try:
        return tomllib.loads(f"v = {raw}")["v"]
    except Exception:
        return None


def store_tin_atomic(cellar_dir: Path, tin_bytes: bytes, tin_hex: str) -> bool:
    shard_dir = cellar_dir / "tin" / tin_hex[:2]
    target = shard_dir / tin_hex
    if target.exists():
        return False
    shard_dir.mkdir(parents=True, exist_ok=True)
    tmp_path = cellar_dir / f"{tin_hex}.{secrets.token_hex(8)}.tmp"
    with open(tmp_path, "wb") as f:
        f.write(tin_bytes)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp_path, target)
    dir_fd = os.open(shard_dir, os.O_RDONLY)
    try:
        os.fsync(dir_fd)
    finally:
        os.close(dir_fd)
    return True


def migrate(data_dir: Path, jargon_dir: Path, apply: bool) -> None:
    mode = "APPLY" if apply else "DRY-RUN"
    print(f"=== Alhalte v2.1 Migration ({mode}) ===")
    print(f"data_dir   : {data_dir}")
    print(f"jargon_dir : {jargon_dir}")

    # 1. Load official Jargon sources and compute BLAKE3 tin IDs
    official_scripts: dict[str, tuple[bytes, bytes, str]] = {}
    for oid in OFFICIAL_IDS:
        p = jargon_dir / f"{oid}.luau"
        if not p.is_file():
            raise FileNotFoundError(f"Missing official jargon script: {p}")
        raw = p.read_bytes()
        digest = blake3_hash(raw)
        official_scripts[oid] = (raw, digest, digest.hex())
        print(f"  official {oid:12s} -> {digest.hex()} ({len(raw)} bytes)")

    default_ext_tins = [official_scripts[oid][2] for oid in DEFAULT_OFFICIAL_IDS]

    # 2. Read accounts and rooms from maitre-d.db
    maitre_db_path = data_dir / "maitre-d" / "maitre-d.db"
    cellar_dir = data_dir / "cellar"
    cellar_db_path = cellar_dir / "cellar.db"
    banquette_dir = data_dir / "banquette"

    accounts: dict[str, dict[str, str]] = {}
    room_owners: list[bytes] = []
    if maitre_db_path.is_file():
        mconn = sqlite3.connect(maitre_db_path)
        for uid_blob, username, dispname, icon_blob in mconn.execute(
            "SELECT user_id, username, dispname, icon FROM accounts"
        ):
            uid_hex = uid_blob.hex().lower()
            accounts[uid_hex] = {
                "username": username or "",
                "dispname": dispname or "",
                "icon": icon_blob.hex().lower() if icon_blob else "",
            }
        seen_owners: set[bytes] = set()
        for (owner_blob,) in mconn.execute("SELECT owner FROM room"):
            if owner_blob not in seen_owners:
                seen_owners.add(owner_blob)
                room_owners.append(owner_blob)
        mconn.close()
    print(f"Loaded {len(accounts)} accounts, {len(room_owners)} distinct room owners.")

    # 3. Store official Jargon scripts in cellar (FS + ownerships)
    if cellar_db_path.is_file() and room_owners:
        now_ts = int(time.time())
        cconn = sqlite3.connect(cellar_db_path)
        files_written = 0
        ownerships_added = 0
        if apply:
            cconn.execute("BEGIN IMMEDIATE")
        for oid, (raw, digest, tin_hex) in official_scripts.items():
            meta = f'filename = "{oid}.luau"\nmimetype = "text/x-luau"\n'
            if apply and store_tin_atomic(cellar_dir, raw, tin_hex):
                files_written += 1
            for owner_blob in room_owners:
                cur = cconn.execute(
                    "SELECT 1 FROM ownerships WHERE owner = ? AND tin_id = ?",
                    (owner_blob, digest),
                ).fetchone()
                if cur is None:
                    ownerships_added += 1
                    if apply:
                        cconn.execute(
                            "INSERT OR IGNORE INTO ownerships (owner, tin_id, timestamp, size, meta) VALUES (?, ?, ?, ?, ?)",
                            (owner_blob, digest, now_ts, len(raw), meta),
                        )
        if apply:
            cconn.commit()
        cconn.close()
        print(f"Cellar official Jargon sync: +{files_written} files, +{ownerships_added} ownership rows.")

    # 4. Migrate each banquette room DB
    if not banquette_dir.is_dir():
        print("No banquette directory found; done.")
        return

    db_files = sorted(banquette_dir.glob("*.db"))
    print(f"Scanning {len(db_files)} room DB(s)...")

    total_ext_updated = 0
    total_msgs_updated = 0

    for db_path in db_files:
        conn = sqlite3.connect(db_path)
        manifests = dict(conn.execute("SELECT manifest_id, body FROM manifests").fetchall())

        # Locate lobby roomdata state & character profile states
        roomdata_state_id: int | None = None
        char_profiles: dict[str, dict[str, Any]] = {}

        for mid, body in manifests.items():
            try:
                doc = tomllib.loads(body)
            except Exception:
                continue
            mid_hex = f"{mid:08x}"
            for st in doc.get("state", []):
                if not isinstance(st, dict):
                    continue
                binding = st.get("binding", "")
                ptr = st.get("ptr")
                if not isinstance(ptr, int):
                    continue
                if mid == 0 and binding == "argenterie.lobby.roomdata":
                    roomdata_state_id = ptr
                elif binding == "argenterie.character.profile":
                    rows = conn.execute(
                        "SELECT key, value FROM states WHERE manifest_id = ? AND state_id = ?",
                        (mid, ptr),
                    ).fetchall()
                    kv = {k: parse_leaf(v) for k, v in rows}
                    char_profiles[mid_hex] = {
                        "name": kv.get("name") if isinstance(kv.get("name"), str) else "",
                        "icon": kv.get("icon") if isinstance(kv.get("icon"), str) else "",
                        "picture": kv.get("picture") if isinstance(kv.get("picture"), str) else "",
                        "faces": kv.get("faces") if isinstance(kv.get("faces"), list) else [],
                    }

        # Migrate lobby roomdata extensions
        room_extensions = list(default_ext_tins)
        if roomdata_state_id is not None:
            row = conn.execute(
                "SELECT value FROM states WHERE manifest_id = 0 AND state_id = ? AND key = 'extensions'",
                (roomdata_state_id,),
            ).fetchone()
            existing_exts = parse_leaf(row[0]) if row else None
            if isinstance(existing_exts, list):
                migrated_exts: list[str] = []
                changed = False
                for item in existing_exts:
                    if not isinstance(item, str) or not item.strip():
                        changed = True
                        continue
                    s = item.strip()
                    if s in official_scripts:
                        tin_hex = official_scripts[s][2]
                        if tin_hex not in migrated_exts:
                            migrated_exts.append(tin_hex)
                        changed = True
                    else:
                        low = s.lower()
                        if low not in migrated_exts:
                            migrated_exts.append(low)
                        if low != s:
                            changed = True
                room_extensions = migrated_exts
                if changed:
                    total_ext_updated += 1
                    print(f"  [{db_path.name}] roomdata.extensions -> {len(migrated_exts)} tin(s)")
                    if apply:
                        conn.execute("BEGIN IMMEDIATE")
                        conn.execute(
                            "INSERT OR REPLACE INTO states (manifest_id, state_id, key, value) VALUES (0, ?, 'extensions', ?)",
                            (roomdata_state_id, _toml_value(migrated_exts)),
                        )
                        conn.commit()
            else:
                total_ext_updated += 1
                print(f"  [{db_path.name}] roomdata.extensions missing -> set default {len(room_extensions)} tin(s)")
                if apply:
                    conn.execute("BEGIN IMMEDIATE")
                    conn.execute(
                        "INSERT OR REPLACE INTO states (manifest_id, state_id, key, value) VALUES (0, ?, 'extensions', ?)",
                        (roomdata_state_id, _toml_value(room_extensions)),
                    )
                    conn.commit()

        # Migrate messages
        msg_updates: list[tuple[str, int, int, int]] = []
        for mid, cid, seq, account_blob, payload in conn.execute(
            "SELECT manifest_id, channel_id, seq, account_id, payload FROM messages ORDER BY manifest_id, channel_id, seq"
        ):
            try:
                root = tomllib.loads(payload)
            except Exception:
                continue
            msg = root.get("message")
            if not isinstance(msg, dict):
                continue
            if msg.get("op") in ("edit", "delete"):
                continue

            changed = False
            char_id = str(msg.get("character_id", "")).strip().lower()
            if char_id and len(char_id) < 8:
                try:
                    char_id = f"{int(char_id, 16):08x}"
                except ValueError:
                    pass
            char = char_profiles.get(char_id) if char_id else None
            acc_hex = account_blob.hex().lower() if account_blob else ""
            acc = accounts.get(acc_hex)

            # 1. speaker
            if not isinstance(msg.get("speaker"), str) or not msg["speaker"].strip():
                resolved_speaker = (
                    (char["name"].strip() if char and char["name"] else "")
                    or (acc["dispname"].strip() if acc and acc["dispname"] else "")
                    or (acc["username"].strip() if acc and acc["username"] else "")
                    or "Anonymous"
                )
                msg["speaker"] = resolved_speaker
                changed = True

            # 2. emotion lookup
            emo_icon = ""
            if char and isinstance(msg.get("emotion"), str) and msg["emotion"].strip():
                emo_label = msg["emotion"].strip()
                for face in char["faces"]:
                    if isinstance(face, dict) and face.get("label") == emo_label:
                        cand = face.get("icon") or face.get("picture") or ""
                        if isinstance(cand, str) and cand.strip():
                            emo_icon = cand.strip()
                            break

            # 3. icon
            if "icon" not in msg:
                if char:
                    msg["icon"] = emo_icon or char["icon"].strip() or char["picture"].strip()
                elif acc:
                    msg["icon"] = acc["icon"]
                else:
                    msg["icon"] = ""
                changed = True

            # 4. picture
            if "picture" not in msg:
                if char:
                    msg["picture"] = emo_icon or char["picture"].strip() or char["icon"].strip()
                else:
                    msg["picture"] = ""
                changed = True

            # 5. lock.extensions
            lock = msg.get("lock")
            if not isinstance(lock, dict):
                lock = {}
                msg["lock"] = lock
                changed = True
            if "extensions" not in lock:
                lock["extensions"] = list(room_extensions)
                changed = True
            elif isinstance(lock["extensions"], list):
                new_exts = [
                    official_scripts[e.strip()][2] if isinstance(e, str) and e.strip() in official_scripts else str(e).strip().lower()
                    for e in lock["extensions"]
                    if isinstance(e, str) and e.strip()
                ]
                if new_exts != lock["extensions"]:
                    lock["extensions"] = new_exts
                    changed = True

            if changed:
                msg_updates.append((serialize_message_doc(msg), mid, cid, seq))

        if msg_updates:
            total_msgs_updated += len(msg_updates)
            print(f"  [{db_path.name}] {len(msg_updates)} message(s) to migrate")
            if apply:
                conn.execute("BEGIN IMMEDIATE")
                conn.executemany(
                    "UPDATE messages SET payload = ? WHERE manifest_id = ? AND channel_id = ? AND seq = ?",
                    msg_updates,
                )
                conn.commit()

        conn.close()

    print(
        f"\nSummary ({mode}): roomdata updated={total_ext_updated}, messages updated={total_msgs_updated}"
    )


def main() -> int:
    parser = argparse.ArgumentParser(description="Migrate Alhalte data-dir to canonical tin Jargon & locked messages.")
    parser.add_argument("--data-dir", type=Path, required=True, help="Path to Alhalte data-dir (e.g. /var/lib/alhalte)")
    parser.add_argument(
        "--jargon-dir",
        type=Path,
        default=Path(__file__).resolve().parent.parent / "jargon" / "official",
        help="Path to jargon/official directory containing *.luau files",
    )
    parser.add_argument("--apply", action="store_true", help="Apply changes (default is dry-run)")
    parser.add_argument("--dry-run", action="store_true", help="Preview changes without modifying files (default)")
    args = parser.parse_args()

    migrate(args.data_dir, args.jargon_dir, apply=args.apply and not args.dry_run)
    return 0


if __name__ == "__main__":
    sys.exit(main())
