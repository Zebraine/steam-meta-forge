use crate::{
    KeyEncoding, VdfError, VdfMap, VdfValue::*, binary::MAX_DEPTH, decode_binary, encode_binary,
};

#[test]
fn round_trip_all_types_and_duplicate_keys_in_both_modes() {
    let mut root = VdfMap::new();
    root.set_path(&["目录", "name"], String("合成".into()))
        .unwrap();
    root.entries_mut().extend([
        ("name".into(), RawString(vec![b'a', 0xf0, 0x80, 0xff])),
        ("signed".into(), Int32(-1_234_567)),
        ("bits".into(), Float32(f32::from_bits(0x7fa1_2345))),
        ("bits".into(), Float32(-0.0)),
        ("pointer".into(), Pointer(0xaabb_ccdd)),
        (
            "wide".into(),
            WideString(vec![0x0041, 0x4e2d, 0xd800, 0x0100]),
        ),
        ("color".into(), Color([1, 2, 0, 255])),
        ("large".into(), Uint64(u64::MAX - 1)),
    ]);
    assert_ne!(Float32(-0.0), Float32(0.0));
    assert_ne!(Float32(f32::from_bits(0x7fa1_2345)), Float32(f32::NAN));
    for mode in [KeyEncoding::StringTable, KeyEncoding::Inline] {
        let mut strings = vec!["unused".to_owned(), "name".to_owned()];
        let bytes = encode_binary(&root, mode, &mut strings).unwrap();
        if mode == KeyEncoding::StringTable {
            assert_eq!(
                strings,
                [
                    "unused", "name", "目录", "signed", "bits", "pointer", "wide", "color", "large"
                ]
            );
        } else {
            assert_eq!(strings, ["unused", "name"]);
        }
        let decoded = decode_binary(&bytes, mode, &strings).unwrap();
        assert_eq!(decoded, root);
        assert_eq!(decoded.get("large").unwrap().as_u64(), Some(u64::MAX - 1));
        assert_eq!(
            decoded.get("bits").unwrap().as_f32().unwrap().to_bits(),
            0x7fa1_2345
        );
        assert_eq!(encode_binary(&decoded, mode, &mut strings).unwrap(), bytes);
        for end in 0..bytes.len() {
            assert!(
                decode_binary(&bytes[..end], mode, &strings).is_err(),
                "accepted prefix of length {end}"
            );
        }
    }
}

#[test]
fn inline_wire_bytes_are_little_endian_and_strings_are_terminated() {
    let bytes = b"\x00m\0\x01s\0text\0\x08\
                  \x02i\0\xfe\xff\xff\xff\
                  \x03f\0\x00\x00\x80\x3f\
                  \x04p\0\x12\x34\x56\x78\
                  \x05w\0A\0\0\x01\0\0\
                  \x06c\0\xde\xad\xbe\xef\
                  \x07u\0\x01\x02\x03\x04\x05\x06\x07\x08\
                  \x08";
    let map = decode_binary(bytes, KeyEncoding::Inline, &[]).unwrap();
    assert_eq!(map.get_path(&["m", "s"]).unwrap().as_str(), Some("text"));
    assert_eq!(map.get("i").unwrap().as_i32(), Some(-2));
    assert_eq!(map.get("f"), Some(&Float32(1.0)));
    assert_eq!(map.get("p"), Some(&Pointer(0x7856_3412)));
    assert_eq!(map.get("w"), Some(&WideString(vec![65, 256])));
    assert_eq!(map.get("c"), Some(&Color([0xde, 0xad, 0xbe, 0xef])));
    assert_eq!(map.get("u"), Some(&Uint64(0x0807_0605_0403_0201)));
    assert_eq!(
        encode_binary(&map, KeyEncoding::Inline, &mut vec![]).unwrap(),
        bytes
    );
}

#[test]
fn table_indices_reuse_the_first_slot_and_values_stay_inline() {
    let mut strings = vec!["a".to_owned(), "a".to_owned()];
    let mut map = VdfMap::new();
    map.set_path(&["a", "child"], String("value".into()))
        .unwrap();
    let bytes = encode_binary(&map, KeyEncoding::StringTable, &mut strings).unwrap();
    assert_eq!(bytes, b"\x00\0\0\0\0\x01\x02\0\0\0value\0\x08\x08");
    assert_eq!(strings, ["a", "a", "child"]);
    assert_eq!(
        decode_binary(
            b"\x00\x01\0\0\0\x01\x02\0\0\0value\0\x0b\x0b",
            KeyEncoding::StringTable,
            &strings
        )
        .unwrap(),
        map
    );
}

#[test]
fn table_slots_are_full_little_endian_u32_indices() {
    let mut table = vec!["duplicate".to_owned(); 0x1_0002];
    let mut map = VdfMap::new();
    map.set("new", String("x".into()));
    let encoded = encode_binary(&map, KeyEncoding::StringTable, &mut table).unwrap();
    assert_eq!(encoded, [1, 2, 0, 1, 0, b'x', 0, 8]);
    assert_eq!(
        decode_binary(&encoded, KeyEncoding::StringTable, &table).unwrap(),
        map
    );
}

#[test]
fn path_operations_preserve_siblings_and_reject_scalar_parents() {
    let mut map = VdfMap::new();
    assert!(map.is_empty());
    assert!(map.get_path(&[]).is_none());
    assert!(map.get_path_mut(&[]).is_none());
    assert!(map.remove_path(&[]).is_none());
    assert!(matches!(
        map.set_path(&[], Int32(1)),
        Err(VdfError::EmptyPath)
    ));
    let path = ["app", "section", "Name"];
    map.set_path(&path, String("before".into())).unwrap();
    *map.get_path_mut(&path).unwrap() = Int32(5);
    let snapshot = map.clone();
    assert!(
        matches!(map.set_path(&["app","section","Name","child"], Int32(1)), Err(VdfError::ExpectedMap { key }) if key == "Name")
    );
    assert_eq!(map, snapshot);
    assert_eq!(map.get_path(&path), Some(&Int32(5)));
    assert!(map.get_path(&["app", "section", "name"]).is_none());
    let section = map
        .get_path_mut(&["app", "section"])
        .unwrap()
        .as_map_mut()
        .unwrap();
    section.set("sibling", Int32(2));
    section.entries_mut().push(("Name".into(), Int32(3)));
    section.set("Name", Int32(4));
    assert_eq!(section.len(), 3);
    assert_eq!(section.get_ignore_ascii_case("NAME"), Some(&Int32(4)));
    assert_eq!(section.entries()[1].0, "sibling");
    assert_eq!(map.remove_path(&path), Some(Int32(4)));
    assert_eq!(map.get_path(&path), Some(&Int32(3)));
    assert_eq!(
        map.get_path(&["app", "section", "sibling"]),
        Some(&Int32(2))
    );
}

#[test]
fn depth_limit_applies_to_both_directions() {
    let mut bytes = [0, b'k', 0].repeat(MAX_DEPTH);
    bytes.extend(vec![8; MAX_DEPTH + 1]);
    let mut map = decode_binary(&bytes, KeyEncoding::Inline, &[]).unwrap();
    assert_eq!(
        encode_binary(&map, KeyEncoding::Inline, &mut vec![]).unwrap(),
        bytes
    );
    bytes.splice(0..0, [0, b'k', 0]);
    bytes.push(8);
    assert!(matches!(
        decode_binary(&bytes, KeyEncoding::Inline, &[]),
        Err(VdfError::DepthLimitExceeded)
    ));
    let mut outer = VdfMap::new();
    assert!(matches!(
        map.set_path(&["p"; MAX_DEPTH + 2], Int32(1)),
        Err(VdfError::DepthLimitExceeded)
    ));
    outer.set("k", Map(map));
    assert!(matches!(
        encode_binary(&outer, KeyEncoding::Inline, &mut vec![]),
        Err(VdfError::DepthLimitExceeded)
    ));
}

#[test]
fn invalid_binary_input_is_rejected() {
    assert!(matches!(
        decode_binary(
            &[1, 1, 0, 0, 0, 0, 8],
            KeyEncoding::StringTable,
            &["a".into()]
        ),
        Err(VdfError::InvalidStringIndex(1))
    ));
    assert!(matches!(
        decode_binary(&[0x99], KeyEncoding::Inline, &[]),
        Err(VdfError::UnknownType(0x99))
    ));
    assert!(matches!(
        decode_binary(&[1, 0xff, 0, 0, 8], KeyEncoding::Inline, &[]),
        Err(VdfError::InvalidUtf8(_))
    ));
    assert!(matches!(
        decode_binary(&[8, 8], KeyEncoding::Inline, &[]),
        Err(VdfError::TrailingBytes(1))
    ));
}

#[test]
fn embedded_nul_rejection_does_not_pollute_the_table() {
    for (key, value) in [
        ("bad\0key", Int32(42)),
        ("bad", String("s\0s".into())),
        ("bad", RawString(vec![0xff, 0, 0xff])),
        ("bad", WideString(vec![1, 0, 2])),
    ] {
        let mut map = VdfMap::new();
        map.set("first", Int32(1));
        map.set(key, value);
        for encoding in [KeyEncoding::Inline, KeyEncoding::StringTable] {
            let mut strings = vec!["old".to_owned()];
            assert!(matches!(
                encode_binary(&map, encoding, &mut strings),
                Err(VdfError::EmbeddedNul)
            ));
            assert_eq!(strings, ["old"]);
        }
    }
}
