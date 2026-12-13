use super::*;

const GRUVBOX: &str = "palette = 0=#1d2021\npalette = 1=#cc241d\nbackground = #1d2021\n\
    foreground = #ebdbb2\ncursor-color = #ebdbb2\nselection-background = #665c54\n";

#[test]
fn a_configuration_comes_to_its_themes_colours_with_its_own_over_them() {
    let named = |name: &str| (name == "Gruvbox Dark Hard").then(|| GRUVBOX.to_owned());
    let config = "# Mine.\ntheme = Gruvbox Dark Hard\nkeybind = shift+enter=text:\\x1b\\r\n";
    let theme = json!({
        "background": "#1d2021",
        "foreground": "#ebdbb2",
        "cursor": "#ebdbb2",
        "palette": ["0=#1d2021", "1=#cc241d"],
    });
    assert_eq!(read(config, named), Some(theme.clone()));
    // What the configuration sets itself stands, wherever in it the theme is named.
    let own = "background = 000000\npalette = 1=#ff0000\npalette = 9=fb4934\ntheme = \"Gruvbox Dark Hard\"\n";
    let mut over = theme.clone();
    over["background"] = json!("#000000");
    over["palette"] = json!(["0=#1d2021", "1=#ff0000", "9=#fb4934"]);
    assert_eq!(read(own, named), Some(over));
    // Of one for the light and one for the dark, the dark.
    let pair = "theme = light:Day, dark:Gruvbox Dark Hard";
    assert_eq!(read(pair, named), Some(theme.clone()));
    // A colour set to nothing, or by a name, is left to the terminal.
    let unset =
        "theme = Gruvbox Dark Hard\ncursor-color =\nforeground = cell-foreground\npalette = 0=red";
    let mut left = theme;
    left.as_object_mut().unwrap().remove("cursor");
    left.as_object_mut().unwrap().remove("foreground");
    assert_eq!(read(unset, named), Some(left));
    // A theme that is not to be found, and a configuration of no colours.
    assert_eq!(read("theme = Gone", named), None);
    assert_eq!(read("font-size = 13\n# background = #000000\n", named), None);
}

#[test]
fn a_configuration_names_the_fonts_of_its_text() {
    let two = "font-family = Fira Code\nfont-size = 13\nfont-family = \"Noto Sans Mono\"\n";
    assert_eq!(families(two), ["Fira Code", "Noto Sans Mono"]);
    // One named as nothing begins the list again.
    assert_eq!(families("font-family = One\nfont-family = \"\"\nfont-family = Two"), ["Two"]);
    // The fonts of one look alone, and a configuration of none, name nothing.
    assert!(families("font-family-bold = Heavy\n# font-family = Gone\ntheme = Day").is_empty());
}

#[test]
fn the_theme_follows_the_configuration_as_it_is_saved() {
    let home = std::env::temp_dir().join(format!("rexy-ghostty-theme-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let (own, elsewhere) = (home.join("ghostty"), home.join("elsewhere"));
    fs::create_dir_all(own.join("themes")).unwrap();
    fs::create_dir_all(&elsewhere).unwrap();
    let (file, config) = (own.join("themes/Mine"), own.join("config"));
    fs::write(&file, "background = #111111\n").unwrap();
    fs::write(&config, "theme = Mine\n").unwrap();
    let mut theme = follow(home.clone());
    let background = |color: &str| Some(json!({ "background": color }));
    assert_eq!(*theme.borrow_and_update(), background("#111111"));
    let mut next = || {
        let began = std::time::Instant::now();
        while !theme.has_changed().unwrap() {
            assert!(began.elapsed() < Duration::from_secs(5), "the theme did not change");
            thread::sleep(Duration::from_millis(10));
        }
        theme.borrow_and_update().clone()
    };
    // The theme's own file, written where it is.
    fs::write(&file, "background = #222222\n").unwrap();
    assert_eq!(next(), background("#222222"));
    // The configuration, saved by putting another file in its place.
    fs::write(own.join("config.new"), "background = #333333\n").unwrap();
    fs::rename(own.join("config.new"), &config).unwrap();
    assert_eq!(next(), background("#333333"));
    // The newer name, which was not there to begin with.
    fs::write(own.join("config.ghostty"), "background = #444444\n").unwrap();
    assert_eq!(next(), background("#444444"));
    // A link to a file kept elsewhere, and that file written where it is kept.
    fs::remove_file(own.join("config.ghostty")).unwrap();
    assert_eq!(next(), background("#333333"));
    fs::write(elsewhere.join("config"), "background = #555555\n").unwrap();
    fs::remove_file(&config).unwrap();
    std::os::unix::fs::symlink(elsewhere.join("config"), &config).unwrap();
    assert_eq!(next(), background("#555555"));
    fs::write(elsewhere.join("config"), "background = #666666\n").unwrap();
    assert_eq!(next(), background("#666666"));
    // Colours that go are not followed: the last are kept.
    fs::write(elsewhere.join("config"), "# None.\n").unwrap();
    thread::sleep(SETTLE * 3);
    assert!(!theme.has_changed().unwrap());
    assert_eq!(*theme.borrow(), background("#666666"));
    // With no one to tell, the next change ends the following.
    drop(theme);
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_theme_with_nowhere_to_hear_of_is_read_once() {
    let home = std::env::temp_dir().join(format!("rexy-ghostty-none-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    assert_eq!(*follow(home).borrow(), None);
}

#[test]
fn the_configuration_is_in_either_file_and_the_newer_name_stands_over_the_older() {
    let home = std::env::temp_dir().join(format!("rexy-ghostty-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(home.join("ghostty")).unwrap();
    let (old, new) = (home.join("ghostty/config"), home.join("ghostty/config.ghostty"));
    // Neither.
    assert_eq!(read_config(&home), None);
    // The new name alone, as Ghostty writes it now.
    fs::write(&new, "theme = Gruvbox Dark Hard\n").unwrap();
    assert!(read_config(&home).unwrap().contains("theme = Gruvbox Dark Hard"));
    // Both: the old is read first, so that the new one's colours stand.
    fs::write(&old, "background = #111111\nfont-family = Old").unwrap();
    fs::write(&new, "background = #222222\nfont-family = New").unwrap();
    let both = read_config(&home).unwrap();
    assert_eq!(families(&both), ["Old", "New"]);
    assert_eq!(read(&both, |_| None), Some(json!({ "background": "#222222" })));
    // The old name alone.
    fs::remove_file(&new).unwrap();
    assert_eq!(families(&read_config(&home).unwrap()), ["Old"]);
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn config_file_includes_expand_omarchy_themes_and_cjk_fallback_without_cycles() {
    let root = std::env::temp_dir().join(format!("rexy-ghostty-includes-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let user_home = root.join("home");
    let config_home = user_home.join(".config");
    let ghostty_dir = config_home.join("ghostty");
    let theme_dir = user_home.join(".local/state/omarchy/current/theme");
    fs::create_dir_all(&ghostty_dir).unwrap();
    fs::create_dir_all(&theme_dir).unwrap();

    fs::write(
        theme_dir.join("ghostty.conf"),
        "background = #282828\nforeground = #d4be98\ncursor-color = #d4be98\npalette = 0=#282828\npalette = 1=#ea6962\n",
    )
    .unwrap();
    fs::write(ghostty_dir.join("cjk-fallback"), "font-family = \"matsunoha-tc-1.0\"\n").unwrap();
    // Self-referential cycle should be ignored cleanly.
    fs::write(ghostty_dir.join("cycle.conf"), "config-file = ?cycle.conf\npalette = 2=#a9b665\n")
        .unwrap();
    fs::write(
        ghostty_dir.join("config"),
        concat!(
            "config-file = ?\"~/.local/state/omarchy/current/theme/ghostty.conf\"\n",
            "config-file = \"?~/.config/ghostty/missing.conf\"\n",
            "config-file = ?cycle.conf\n",
            "font-family = \"Monaspace Neon NF\"\n",
            "foreground = #ebdbb2\n",
            "config-file = ?cjk-fallback\n",
        ),
    )
    .unwrap();

    let expanded = read_config_in(&config_home, Some(&user_home)).unwrap();
    assert_eq!(families(&expanded), ["Monaspace Neon NF", "matsunoha-tc-1.0"]);
    assert_eq!(
        read(&expanded, |_| None),
        Some(json!({
            "background": "#282828",
            "foreground": "#ebdbb2",
            "cursor": "#d4be98",
            "palette": ["0=#282828", "1=#ea6962", "2=#a9b665"],
        }))
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn included_theme_follows_omarchy_atomic_directory_swap() {
    let root = std::env::temp_dir().join(format!("rexy-ghostty-swap-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let user_home = root.join("home");
    let config_home = user_home.join(".config");
    let ghostty_dir = config_home.join("ghostty");
    let current_dir = user_home.join(".local/state/omarchy/current");
    let theme_dir = current_dir.join("theme");
    let next_dir = current_dir.join("next-theme");
    let old_dir = current_dir.join("old-theme");
    fs::create_dir_all(&ghostty_dir).unwrap();
    fs::create_dir_all(&theme_dir).unwrap();

    fs::write(theme_dir.join("ghostty.conf"), "background = #282828\n").unwrap();
    fs::write(
        ghostty_dir.join("config"),
        "config-file = ?\"~/.local/state/omarchy/current/theme/ghostty.conf\"\n",
    )
    .unwrap();

    let mut theme = follow_in(config_home, Some(user_home));
    let background = |color: &str| Some(json!({ "background": color }));
    assert_eq!(*theme.borrow_and_update(), background("#282828"));

    let mut next = || {
        let began = std::time::Instant::now();
        while !theme.has_changed().unwrap() {
            assert!(began.elapsed() < Duration::from_secs(5), "the theme did not change");
            thread::sleep(Duration::from_millis(10));
        }
        theme.borrow_and_update().clone()
    };

    // Simulate `omarchy-theme-set`: stage `next-theme` and swap it into `theme`.
    fs::create_dir_all(&next_dir).unwrap();
    fs::write(next_dir.join("ghostty.conf"), "background = #1a1b26\n").unwrap();
    fs::rename(&theme_dir, &old_dir).unwrap();
    fs::rename(&next_dir, &theme_dir).unwrap();
    fs::remove_dir_all(&old_dir).unwrap();
    assert_eq!(next(), background("#1a1b26"));

    // Verify watches re-armed onto the newly swapped `theme` directory.
    fs::write(theme_dir.join("ghostty.conf"), "background = #eff1f5\n").unwrap();
    assert_eq!(next(), background("#eff1f5"));

    drop(theme);
    fs::remove_dir_all(&root).unwrap();
}
