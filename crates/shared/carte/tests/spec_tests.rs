//! Specification tests for `alhalte-core`.

use std::str::FromStr;

use carte::{
    Address64, AuthTable, Head96, ManifestDoc, ManifestId, PermBits, PostMask, PostMaskTable,
    RestaurantConfig, RoomAuth, RoomId, TinId, UserId, default_root_manifest_toml,
};

// spec: ARCHITECTURE.md#ID表現 TinId blake3 hash & shard prefix
#[test]
fn tin_id_blake3_and_shard_prefix() {
    let tid = TinId::hash_bytes(b"alhalte");
    let hex_str = tid.to_hex();
    assert_eq!(hex_str.len(), 64);
    assert_eq!(tid.shard_prefix(), &hex_str[..2]);
    assert_eq!(TinId::from_str(&hex_str).unwrap(), tid);
}

// spec: ARCHITECTURE.md#ID表現 RoomId 64-bit (54-bit entropy + 10-bit zero padding) & 9-char Base64URL
#[test]
fn room_id_54bit_base64url_roundtrip() {
    assert_eq!(RoomId::LEN, 8);
    assert_eq!(RoomId::CHAR_LEN, 9);

    let zero = RoomId::from_u64(0).unwrap();
    assert_eq!(zero.to_base64url(), "AAAAAAAAA");
    assert_eq!(zero.to_string(), "AAAAAAAAA");
    assert_eq!(RoomId::from_str("AAAAAAAAA").unwrap(), zero);
    assert_eq!(zero.to_hex(), "0000000000000000");

    let max_54 = (1u64 << 54) - 1;
    let max_rid = RoomId::from_u64(max_54).unwrap();
    assert_eq!(max_rid.to_base64url(), "_________");
    assert_eq!(RoomId::from_str("_________").unwrap(), max_rid);
    assert_eq!(max_rid.as_u64(), max_54);

    // URL-safe '-' (62) and '_' (63)
    let mixed = RoomId::from_str("Ab09-_XYZ").unwrap();
    assert_eq!(mixed.to_base64url(), "Ab09-_XYZ");
    assert_eq!(format!("{mixed:?}"), "RoomId(Ab09-_XYZ)");
    assert_eq!(RoomId::from_slice(mixed.as_bytes()).unwrap(), mixed);

    // Serde TOML roundtrip uses 9-char Base64URL
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Wrap {
        room_id: RoomId,
    }
    let wrapped = Wrap { room_id: mixed };
    let serialized = toml::to_string(&wrapped).unwrap();
    assert!(serialized.contains("room_id = \"Ab09-_XYZ\""));
    let parsed: Wrap = toml::from_str(&serialized).unwrap();
    assert_eq!(parsed, wrapped);

    // Upper 10 bits must be zero in from_u64 / from_slice; from_raw masks them
    assert!(RoomId::from_u64(1u64 << 54).is_err());
    assert!(RoomId::from_u64(u64::MAX).is_err());
    assert!(RoomId::from_slice(&[0xff; 8]).is_err());
    assert!(RoomId::from_slice(&[0u8; 7]).is_err());
    let masked = RoomId::from_raw([0xff; 8]);
    assert_eq!(masked, max_rid);
    assert_eq!(masked.as_u64() >> 54, 0);

    // Random RoomIds always have upper 10 bits zero and valid 9-char encoding
    for _ in 0..32 {
        let r = RoomId::random().unwrap();
        assert_eq!(r.as_u64() >> 54, 0);
        let s = r.to_base64url();
        assert_eq!(s.len(), 9);
        assert!(
            s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        assert_eq!(RoomId::from_str(&s).unwrap(), r);
    }

    // Reject wrong length and invalid characters
    assert!(RoomId::from_str("").is_err());
    assert!(RoomId::from_str("AAAAAAAA").is_err());
    assert!(RoomId::from_str("AAAAAAAAAA").is_err());
    assert!(RoomId::from_str(&"0".repeat(32)).is_err());
    assert!(RoomId::from_str("ABCD+EFGH").is_err());
    assert!(RoomId::from_str("ABCD/EFGH").is_err());
    assert!(RoomId::from_str("ABCDEFGH=").is_err());
}

// spec: ARCHITECTURE.md#ID表現 Address64 & Head96 roundtrip
#[test]
fn address64_and_head96_roundtrip() {
    let addr = Address64::new(ManifestId(0x0123_4567), 0x89ab_cdef);
    assert_eq!(addr.to_hex(), "0123456789abcdef");
    assert_eq!(addr.manifest_id(), ManifestId(0x0123_4567));
    assert_eq!(addr.local_id(), 0x89ab_cdef);
    assert_eq!(Address64::from_str("0123456789abcdef").unwrap(), addr);

    let head = Head96::new(ManifestId(1), 2, 3);
    assert_eq!(head.to_hex(), "000000010000000200000003");
    assert_eq!(Head96::from_str(&head.to_hex()).unwrap(), head);
    assert_eq!(head.channel_address(), Address64::new(ManifestId(1), 2));
}

// spec: ARCHITECTURE.md#権限モデル r-auth, c-auth, and postmask (GM / PL / Spectator / Omniscient)
#[test]
fn postmask_evaluation_matches_roles() {
    let gm = UserId::from_raw([1u8; 16]);
    let spectator = UserId::from_raw([2u8; 16]);
    let omni = UserId::from_raw([3u8; 16]);
    let pl = UserId::from_raw([4u8; 16]);

    let mut r_auth = AuthTable::new(PermBits::READ_WRITE);
    r_auth.users.insert(gm, PermBits::ALL);
    r_auth.users.insert(spectator, PermBits::READ);
    r_auth.users.insert(omni, PermBits::READ);

    let mut postmask = PostMaskTable::new(PostMask::PASSTHROUGH);
    postmask
        .users
        .insert(gm, PostMask::from_u64(0b0111_1111).unwrap());
    postmask.users.insert(spectator, PostMask::SPECTATOR);
    postmask.users.insert(omni, PostMask::OMNISCIENT_SPECTATOR);

    let room_auth = RoomAuth { r_auth, postmask };

    // Secret state: default = 0b000, only pl has 0b111
    let mut secret_table = AuthTable::new(PermBits::NONE);
    secret_table.users.insert(pl, PermBits::ALL);

    // GM: OR 0b111, AND 0b111 -> 0b111 even on secret state
    assert_eq!(
        room_auth.eval_c_auth(&secret_table, Some(gm)),
        PermBits::ALL
    );
    // PL: passthrough -> 0b111 on own secret
    assert_eq!(
        room_auth.eval_c_auth(&secret_table, Some(pl)),
        PermBits::ALL
    );
    // Spectator: OR 0b000, AND 0b100 -> cannot read secret
    assert_eq!(
        room_auth.eval_c_auth(&secret_table, Some(spectator)),
        PermBits::NONE
    );
    // Omniscient spectator: OR 0b100, AND 0b100 -> CAN read secret, CANNOT write
    assert_eq!(
        room_auth.eval_c_auth(&secret_table, Some(omni)),
        PermBits::READ
    );

    // Public writable channel: default = 0b110
    let public_table = AuthTable::new(PermBits::READ_WRITE);
    // Spectator: stripped of write -> READ only
    assert_eq!(
        room_auth.eval_c_auth(&public_table, Some(spectator)),
        PermBits::READ
    );
    // Unauthenticated user: default 0b110 + passthrough -> READ_WRITE
    assert_eq!(
        room_auth.eval_c_auth(&public_table, None),
        PermBits::READ_WRITE
    );
}

// spec: ARCHITECTURE.md#manifest root manifest 0 & non-root validation
#[test]
fn manifest_root_and_non_root_validation() {
    let master = UserId::from_raw([0xab; 16]);
    let root_toml = default_root_manifest_toml(master);
    let root_doc = ManifestDoc::parse(ManifestId::ROOT, &root_toml).unwrap();
    let room = root_doc.room.as_ref().unwrap();
    assert!(room.auth.eval_r_auth(Some(master)).can_own());
    assert_eq!(room.auth.eval_r_auth(None), PermBits::READ_WRITE);

    // Non-root cannot contain [room]
    assert!(ManifestDoc::parse(ManifestId(1), &root_toml).is_err());

    // Root cannot drop all owners
    let ownerless = r#"
[room.auth]
default = 0b0110

[room.postmask]
default = 0b00001111
"#;
    assert!(ManifestDoc::parse(ManifestId::ROOT, ownerless).is_err());

    // Valid non-root manifest
    let uid = master.to_hex();
    let scene_toml = format!(
        r#"
[meta]
scheme = "argenterie.scene"

[meta.auth]
default = 0b0100
"{uid}" = 0b0111

[[state]]
binding = "argenterie.scene.tabletop"
ptr = 0x00000001

[state.auth]
default = 0b0110

[[channel]]
binding = "argenterie.scene.log.scene"
ptr = 0x00000001

[channel.auth]
default = 0b0110
"#
    );
    let doc = ManifestDoc::parse(ManifestId(1), &scene_toml).unwrap();
    assert_eq!(doc.meta.as_ref().unwrap().scheme, "argenterie.scene");
    assert!(doc.find_state(1).is_some());
    assert!(doc.find_channel(1).is_some());

    // Duplicate ptr rejected
    let dup_toml = r#"
[meta]
scheme = "argenterie.scene"
[meta.auth]
default = 0b0100

[[state]]
binding = "a"
ptr = 1
[state.auth]
default = 0b0110

[[state]]
binding = "b"
ptr = 1
[state.auth]
default = 0b0110
"#;
    assert!(ManifestDoc::parse(ManifestId(2), dup_toml).is_err());
}

// spec: ARCHITECTURE.md#Restaurant.toml default config parsing
#[test]
fn restaurant_config_parses_repo_default() {
    let cfg =
        RestaurantConfig::load_file(std::path::Path::new("../../../Restaurant.toml")).unwrap();
    assert_eq!(cfg.cellar.bindable_per_account, 1024);
    assert_eq!(cfg.cellar.inode_per_account, 2048);
    assert_eq!(cfg.cellar.meta_size_limit, 4);
    assert_eq!(cfg.cellar.meta_size_limit_bytes(), 4096);
    assert_eq!(cfg.maitre_d.banquette_limit, 256);
    assert_eq!(cfg.banquette.manifest.size_limit, 256);
    assert_eq!(cfg.banquette.state.dirty_buffer, 32);
}
