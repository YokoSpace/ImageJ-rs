use ij_app::action::{AppAction, MENU_TREE, MenuKind};
use ij_session::generated_commands::{COMMAND_SPECS, ExecutionTier};
use std::collections::BTreeMap;

#[test]
fn ledger_sections_match_imagej_properties() {
    let mut sections = BTreeMap::new();
    let mut section = None;
    for line in include_str!("../../../original_imagej/IJ_Props.txt").lines() {
        if let Some(heading) = line.strip_prefix("# Plugins installed in the ") {
            let (path, kind) = heading.rsplit_once(' ').unwrap();
            assert!(matches!(kind, "menu" | "submenu"));
            section = Some(path);
        } else if let Some((key, _)) = line.split_once("=\"") {
            if key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                assert!(sections.insert(key, section.unwrap()).is_none());
            }
        }
    }
    assert_eq!(sections.len(), 340);
    let mut wrong = Vec::new();
    for spec in COMMAND_SPECS
        .iter()
        .filter(|s| !s.prop_key.starts_with("menus_"))
    {
        let expected = sections
            .remove(spec.prop_key)
            .unwrap_or_else(|| panic!("unexpected key {}", spec.prop_key));
        if expected != spec.section {
            wrong.push((spec.prop_key, expected, spec.section));
        }
    }
    assert!(sections.is_empty(), "missing keys {sections:?}");
    assert!(
        wrong.is_empty(),
        "{} incorrect sections, first {:?}",
        wrong.len(),
        wrong.first()
    );
}

#[test]
fn native_commands_resolve_to_their_menu_actions() {
    use AppAction::*;
    use ExecutionTier::{RustNative, RustTier1};

    // Menus.java 107-224 and IJ_Props.txt define the command targets.
    let expected = [
        ("menus_01", RustTier1, OpenTiff),
        ("menus_13", RustTier1, Save),
        ("menus_17", RustTier1, Undo),
        ("menus_27", RustTier1, Invert),
        ("menus_28", RustTier1, ConvertTo8Bit),
        ("menus_29", RustTier1, ConvertTo16Bit),
        ("menus_30", RustTier1, ConvertTo32Bit),
        ("menus_32", RustTier1, ConvertToRgb),
        ("menus_40", RustTier1, Duplicate),
        ("menus_46", RustNative, FindMaxima),
        ("menus_47", RustNative, EnhanceContrast),
        ("menus_49", RustNative, SubtractBackground),
        ("menus_50", RustTier1, Measure),
        ("menus_55", RustTier1, ClearResults),
        ("menus_56", RustTier1, SetMeasurements),
        ("menus_58", RustNative, Calibrate),
        ("menus_59", RustTier1, Histogram),
        ("import01", RustNative, ImportSequence),
        ("import02", RustNative, ImportRaw),
        ("import04", RustNative, ImportTextImage),
        ("save01", RustTier1, SaveAs),
        ("save02", RustNative, SaveAsGif),
        ("save03", RustTier1, SaveAsJpeg),
        ("save04", RustNative, SaveAsTextImage),
        ("save06", RustNative, SaveAsRaw),
        ("save07", RustNative, SaveSequence),
        ("save09", RustNative, SaveAsBmp),
        ("save10", RustTier1, SaveAsPng),
        ("save16", RustTier1, SaveResults),
        ("selection11", RustNative, CreateSelection),
        ("selection12", RustNative, CreateMask),
        ("adjust01", RustTier1, BrightnessContrast),
        ("adjust04", RustNative, Threshold),
        ("adjust06", RustNative, Size),
        ("color01", RustNative, SplitChannels),
        ("color02", RustNative, MergeChannels),
        ("stacks01", RustNative, AddSlice),
        ("stacks02", RustNative, DeleteSlice),
        ("stacks07", RustNative, ImagesToStack),
        ("stacks08", RustNative, StackToImages),
        ("stacks12", RustNative, ZProject),
        ("binary01", RustNative, MakeBinary),
        ("binary02", RustNative, ConvertToMask),
        ("fft01", RustNative, Fft),
        ("fft02", RustNative, InverseFft),
    ];
    assert_eq!(
        COMMAND_SPECS
            .iter()
            .filter(|s| s.tier != ExecutionTier::JavaBridge)
            .count(),
        expected.len()
    );
    for (key, tier, action) in expected {
        let spec = COMMAND_SPECS.iter().find(|s| s.prop_key == key).unwrap();
        assert_eq!(spec.tier, tier, "{key}");
        let path = match spec.section {
            "Menus.java (file)" => "File",
            "Menus.java (edit)" => "Edit",
            "Menus.java (image)" => "Image",
            "Menus.java (imageType)" => "Image/Type",
            "Menus.java (process)" => "Process",
            "Menus.java (analyzeMenu)" => "Analyze",
            section => section,
        };
        let mut nodes = MENU_TREE;
        for part in path.split('/') {
            nodes = match nodes
                .iter()
                .find(|node| node.label == part)
                .map(|node| node.kind)
            {
                Some(MenuKind::Submenu(children)) => children,
                _ => panic!("{key}: missing submenu {path}"),
            };
        }
        let actions: Vec<_> = nodes
            .iter()
            .filter(|node| node.label == spec.label)
            .filter_map(|node| match node.kind {
                MenuKind::Item(action) => Some(action),
                _ => None,
            })
            .collect();
        assert_eq!(actions, [action], "{key}: {path}/{:?}", spec.label);
    }
}
