//! Translate egui events once, preserving physical key identity without typing twice.
//! Every key reaches the terminal as itself: the window is told not to turn Ctrl+C,
//! X and V into clipboard events. A key is also spelled here as Rex's keymaps spell it.
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use eframe::egui::{ColorImage, Event, ImeEvent, Key, Modifiers};

use crate::{
    model::{self, Action},
    upload::File,
};

#[derive(Default)]
pub struct Keyboard {
    held: HashMap<Key, Held>,
    pub preedit: String,
    /// An input method was last heard to be composing something.
    composing: bool,
    /// The Super keys that are down, left and right.
    supers: [bool; 2],
    /// A key about to be translated that a function on the server answers to,
    /// and the keys before it in its sequence, if any, as Rex spells them.
    pub prefix: Option<(Key, Vec<String>)>,
}

struct Held {
    pane: String,
    key: String,
    code: String,
    modifiers: u8,
}

impl Keyboard {
    /// Drop the news that nothing is being composed when nothing was. On Wayland
    /// it comes in answer to the input method being told where the cursor is, and
    /// that is told it after every frame that had news: each would bring on the
    /// next, and the window would draw without end.
    pub fn settle(&mut self, events: &mut Vec<Event>) {
        events.retain(|event| {
            let Event::Ime(ImeEvent::Preedit { text, .. }) = event else {
                return true;
            };
            let composing = !text.is_empty();
            std::mem::replace(&mut self.composing, composing) || composing
        });
    }

    /// Note which Super keys are down. egui counts Super among the modifiers only
    /// on a Mac, so it is told from its own presses and releases, whatever they
    /// were meant for.
    pub fn watch(&mut self, events: &mut [Event]) {
        for event in events {
            match event {
                Event::Key { key, physical_key, pressed, modifiers, .. } => {
                    match physical_key.unwrap_or(*key) {
                        Key::SuperLeft => self.supers[0] = *pressed,
                        Key::SuperRight => self.supers[1] = *pressed,
                        _ => {}
                    }
                    // A chord can be pressed and released in one frame. Keep
                    // the Super state at this event, not at the end of the batch.
                    modifiers.mac_cmd |= self.supers.contains(&true);
                }
                // Its release goes to whatever window has the keyboard by then.
                Event::WindowFocused(false) => self.supers = [false; 2],
                _ => {}
            }
        }
    }

    /// The modifiers held, as bits, Super among them.
    pub fn bits(&self, modifiers: Modifiers) -> u8 {
        let mut modifiers = modifiers;
        modifiers.mac_cmd |= self.supers.contains(&true);
        modifier_bits(modifiers)
    }

    pub fn translate(&mut self, pane: &str, events: &[Event]) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut used_text = HashSet::new();
        let key_action = |held: &Held, modifiers, pressed, repeat| Action::Key {
            pane: held.pane.clone(),
            key: held.key.clone(),
            code: held.code.clone(),
            modifiers,
            pressed,
            repeat,
            served: None,
        };
        for (index, event) in events.iter().enumerate() {
            match event {
                Event::Key { key, physical_key, pressed: false, modifiers, .. } => {
                    if let Some(held) = self.held.remove(&physical_key.unwrap_or(*key)) {
                        actions.push(key_action(&held, modifier_bits(*modifiers), false, false));
                    }
                }
                Event::Key { key, physical_key, pressed: true, modifiers, repeat } => {
                    let identity = physical_key.unwrap_or(*key);
                    // A key that types nothing is named for what it does, not for
                    // where it is: with NumLock off, the 8 of a number pad is Up.
                    let named = if is_printable(*key) { identity } else { *key };
                    let Some(code) = key_code(named) else {
                        continue;
                    };
                    // The text this press typed follows it, before any other key event.
                    let text = events
                        .iter()
                        .enumerate()
                        .skip(index + 1)
                        .take_while(|(_, e)| !matches!(e, Event::Key { .. }))
                        .find_map(|(i, e)| match e {
                            Event::Text(text) => Some((i, text)),
                            _ => None,
                        });
                    let bits = modifier_bits(*modifiers);
                    let chord = bits & (model::CTRL | model::SUPER) != 0;
                    let key = match text {
                        Some((i, text)) => {
                            used_text.insert(i);
                            if chord {
                                logical_text(*key).unwrap_or_default()
                            } else {
                                text.clone()
                            }
                        }
                        // During compose/dead-key input the final text arrives separately.
                        None if is_printable(*key) && !chord && !modifiers.alt => continue,
                        None => logical_text(*key).unwrap_or_default(),
                    };
                    let held = Held { pane: pane.into(), key, code, modifiers: bits };
                    let mut pressed = key_action(&held, bits, true, *repeat);
                    if let Action::Key { served, .. } = &mut pressed
                        && let Some(before) = self.prefix.take_if(|(key, _)| *key == identity)
                    {
                        *served = Some(before.1);
                    }
                    actions.push(pressed);
                    self.held.insert(identity, held);
                }
                Event::Text(text) if !used_text.contains(&index) && !text.is_empty() => {
                    actions.push(Action::Text { pane: pane.into(), text: text.clone() });
                }
                Event::Paste(text) => {
                    actions.push(Action::Paste { pane: pane.into(), text: text.clone() })
                }
                // A picture has no text to type. It is sent to the pane's machine
                // as a file, and where it is kept there is typed.
                Event::PasteImage(image) => {
                    let files = png(image).map(|png| vec![File::Pasted("clipboard.png", png)]);
                    let upload = |files| Action::Upload { pane: pane.into(), files };
                    actions.extend(files.map(upload));
                }
                Event::Ime(ImeEvent::Preedit { text, .. }) => {
                    self.preedit.clone_from(text);
                }
                Event::Ime(ImeEvent::Commit(text)) => {
                    self.preedit.clear();
                    if !text.is_empty() {
                        actions.push(Action::Text { pane: pane.into(), text: text.clone() });
                    }
                }
                Event::WindowFocused(false) => {
                    let released = self.held.drain();
                    let release =
                        |(_, held): (_, Held)| key_action(&held, held.modifiers, false, false);
                    actions.extend(released.map(release));
                    self.preedit.clear();
                }
                _ => {}
            }
        }
        actions
    }
}

/// A picture as a PNG file.
fn png(image: &ColorImage) -> Option<Arc<[u8]>> {
    let (mut file, [width, height]) = (Vec::new(), image.size);
    let mut encoder = png::Encoder::new(&mut file, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_compression(png::Compression::Fast);
    let pixels: Vec<u8> =
        image.pixels.iter().flat_map(|pixel| pixel.to_srgba_unmultiplied()).collect();
    encoder.write_header().ok()?.write_image_data(&pixels).ok()?;
    Some(file.into())
}

/// A copy chord still presses and releases its modifiers. Those must leave the
/// selection in place, so that the copy has something to copy.
pub fn clears_selection(action: &Action) -> bool {
    match action {
        Action::Text { text, .. } | Action::Paste { text, .. } => !text.is_empty(),
        Action::Key { pressed: true, code, .. } => !model::is_modifier(code),
        _ => false,
    }
}

/// Escape as Rex spells it.
pub const ESCAPE: &str = "esc";

/// The modifiers as Rex spells them, in the order it writes them.
const MODIFIERS: [(u8, &str); 4] =
    [(model::CTRL, "ctrl"), (model::ALT, "alt"), (model::SHIFT, "shift"), (model::SUPER, "cmd")];

/// The two ways Rex spells a key pressed with these modifiers: by what it types,
/// as `ctrl+shift+d`, and by its place on the keyboard, as `ctrl+shift+[KeyD]`.
/// None for a modifier, which alone is no chord, and for a key Rex has no name for.
pub fn spellings(key: Key, physical: Option<Key>, modifiers: u8) -> Option<Vec<String>> {
    let place = physical.unwrap_or(key);
    let code = key_code(place).filter(|code| !model::is_modifier(code))?;
    // Rex writes a key without Shift applied. Of a symbol typed with Shift, all
    // that is known is the key's place, which is taken for a US keyboard's.
    let symbol = is_printable(key) && !between(key, Key::A, Key::Z);
    let plain = if modifiers & model::SHIFT != 0 && symbol { unshifted(place) } else { key };
    let name = match logical_text(plain) {
        Some(text) if !text.trim().is_empty() => text,
        _ if plain == Key::Escape => ESCAPE.to_owned(),
        _ => plain.name().to_lowercase(),
    };
    // `page_up` is PageUp in a place's name.
    let capital = |word: &str| word[..1].to_uppercase() + &word[1..];
    let place: String = code.split('_').map(capital).collect();
    let held = MODIFIERS.iter().filter(|(bit, _)| modifiers & bit != 0);
    let held: String = held.map(|(_, name)| format!("{name}+")).collect();
    Some(vec![format!("{held}{name}"), format!("{held}[{place}]")])
}

/// The press of a key that Rex spells, such as `ctrl+b`, in a pane.
pub fn press(pane: &str, chord: &str) -> Option<Action> {
    let (held, name) = chord.rsplit_once('+').unwrap_or(("", chord));
    let bit = |held: &str| Some(MODIFIERS.iter().find(|(_, name)| *name == held)?.0);
    let modifiers = held.split('+').filter(|held| !held.is_empty()).map(bit);
    let spelled =
        |key: &&Key| spellings(**key, None, 0).is_some_and(|s| s.iter().any(|s| s == name));
    let key = *Key::ALL.iter().find(spelled)?;
    Some(Action::Key {
        pane: pane.into(),
        key: logical_text(key).unwrap_or_default(),
        code: key_code(key)?,
        modifiers: modifiers.sum::<Option<u8>>()?,
        pressed: true,
        repeat: false,
        served: None,
    })
}

/// Take key presses out of a frame's events, by their places among them, and
/// with each the text it typed, which follows it before any other key event.
pub fn remove(events: &mut Vec<Event>, taken: &[usize]) {
    let (mut index, mut typed) = (0, false);
    events.retain(|event| {
        index += 1;
        match event {
            Event::Key { .. } => {
                typed = taken.contains(&(index - 1));
                !typed
            }
            Event::Text(_) => !std::mem::take(&mut typed),
            _ => true,
        }
    });
}

pub(super) fn modifier_bits(mods: Modifiers) -> u8 {
    (u8::from(mods.shift) * model::SHIFT)
        | (u8::from(mods.ctrl) * model::CTRL)
        | (u8::from(mods.alt) * model::ALT)
        | (u8::from(mods.mac_cmd) * model::SUPER)
}

/// The unshifted key for a shifted symbol when it arrives without a physical key.
fn unshifted(key: Key) -> Key {
    match key {
        Key::OpenCurlyBracket => Key::OpenBracket,
        Key::CloseCurlyBracket => Key::CloseBracket,
        Key::Plus => Key::Equals,
        Key::Colon => Key::Semicolon,
        Key::Pipe => Key::Backslash,
        Key::Questionmark => Key::Slash,
        Key::Exclamationmark => Key::Num1,
        _ => key,
    }
}

fn between(key: Key, first: Key, last: Key) -> bool {
    (first as u8..=last as u8).contains(&(key as u8))
}

/// Keys whose press is expected to arrive with text of its own.
fn is_printable(key: Key) -> bool {
    !matches!(key, Key::Enter | Key::Tab) && logical_text(key).is_some()
}

fn logical_text(key: Key) -> Option<String> {
    let text = match key {
        Key::Enter => "\n",
        Key::Tab => "\t",
        Key::Space => " ",
        Key::Colon => ":",
        Key::Comma => ",",
        Key::Backslash => "\\",
        Key::Slash => "/",
        Key::Pipe => "|",
        Key::Questionmark => "?",
        Key::Exclamationmark => "!",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::OpenCurlyBracket => "{",
        Key::CloseCurlyBracket => "}",
        Key::Backtick => "`",
        Key::Minus => "-",
        Key::Period => ".",
        Key::Plus => "+",
        Key::Equals => "=",
        Key::Semicolon => ";",
        Key::Quote => "'",
        _ if between(key, Key::Num0, Key::Z) => return Some(key.name().to_lowercase()),
        _ => return None,
    };
    Some(text.into())
}

fn key_code(key: Key) -> Option<String> {
    let code = match key {
        Key::ArrowDown => "arrow_down",
        Key::ArrowLeft => "arrow_left",
        Key::ArrowRight => "arrow_right",
        Key::ArrowUp => "arrow_up",
        Key::Escape => "escape",
        Key::Tab => "tab",
        Key::Backspace => "backspace",
        Key::Enter => "enter",
        Key::Space => "space",
        Key::Insert => "insert",
        Key::Delete => "delete",
        Key::Home => "home",
        Key::End => "end",
        Key::PageUp => "page_up",
        Key::PageDown => "page_down",
        Key::Copy => "copy",
        Key::Cut => "cut",
        Key::Paste => "paste",
        Key::Colon | Key::Semicolon => "semicolon",
        Key::Comma => "comma",
        Key::Backslash | Key::Pipe => "backslash",
        Key::Slash | Key::Questionmark => "slash",
        Key::OpenBracket | Key::OpenCurlyBracket => "bracket_left",
        Key::CloseBracket | Key::CloseCurlyBracket => "bracket_right",
        Key::Backtick => "backquote",
        Key::Minus => "minus",
        Key::Period => "period",
        Key::Plus | Key::Equals => "equal",
        Key::Quote => "quote",
        Key::Exclamationmark => "digit_1",
        Key::ShiftLeft => "shift_left",
        Key::ShiftRight => "shift_right",
        Key::ControlLeft => "control_left",
        Key::ControlRight => "control_right",
        Key::AltLeft => "alt_left",
        Key::AltRight => "alt_right",
        Key::SuperLeft => "meta_left",
        Key::SuperRight => "meta_right",
        Key::IntlBackslash => "intl_backslash",
        _ if between(key, Key::Num0, Key::Num9) => return Some(format!("digit_{}", key.name())),
        _ if between(key, Key::A, Key::Z) => {
            return Some(format!("key_{}", key.name().to_lowercase()));
        }
        // The server knows none past this.
        _ if between(key, Key::F1, Key::F25) => return Some(key.name().to_lowercase()),
        _ => return None,
    };
    Some(code.into())
}

#[cfg(test)]
#[path = "../../tests/unit/ui_input.rs"]
mod tests;
