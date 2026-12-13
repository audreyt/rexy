use super::{
    matrix::{self, SIZE},
    pair, qr,
};

/// The modules a scanner reads back from the drawn lines, margin removed.
fn scanned(lines: &[String]) -> Vec<Vec<bool>> {
    let mut rows: Vec<Vec<bool>> = Vec::new();
    for line in lines {
        let cells: Vec<char> = line.chars().collect();
        assert_eq!(cells.len(), SIZE + 8, "{line:?}");
        let half = |upper: bool| {
            cells
                .iter()
                .map(|c| if upper { "▀█".contains(*c) } else { "▄█".contains(*c) })
                .collect()
        };
        rows.push(half(true));
        rows.push(half(false));
    }
    rows.truncate(SIZE + 8);
    assert!(rows[..4].iter().chain(&rows[SIZE + 4..]).flatten().all(|dark| !dark));
    rows[4..SIZE + 4].iter().map(|row| row[4..SIZE + 4].to_vec()).collect()
}

/// Whether a module belongs to a pattern or the format, worked out afresh.
fn functional(x: usize, y: usize) -> bool {
    let near =
        |cx: usize, cy: usize, reach: usize| x.abs_diff(cx) <= reach && y.abs_diff(cy) <= reach;
    let finder = near(3, 3, 4) || near(37, 3, 4) || near(3, 37, 4);
    let format = (x == 8 && (y <= 8 || y >= 33)) || (y == 8 && (x <= 8 || x >= 33));
    finder || near(34, 34, 2) || x == 6 || y == 6 || format
}

/// The bytes a scanner decodes from the modules: the format gives the mask,
/// the zigzag gives the codewords, and the first block's data the link.
fn decoded(modules: &[Vec<bool>]) -> Vec<u8> {
    let format = (0..15).fold(0u16, |bits, at| {
        let (x, y) = matrix::slots()[0][at];
        bits | u16::from(modules[y][x]) << at
    });
    let mask = ((format ^ 0x5412) >> 10 & 7) as u8;
    let mut bits = Vec::new();
    let mut right = SIZE as isize - 1;
    while right >= 1 {
        if right == 6 {
            right = 5;
        }
        for vertical in 0..SIZE {
            let y = if (right + 1) & 2 == 0 { SIZE - 1 - vertical } else { vertical };
            for x in [right as usize, right as usize - 1] {
                if !functional(x, y) {
                    bits.push(modules[y][x] ^ matrix::flips(mask, x, y));
                }
            }
        }
        right -= 2;
    }
    assert_eq!(bits.len(), 1383);
    let codewords: Vec<u8> = bits
        .chunks(8)
        .take(172)
        .map(|b| b.iter().fold(0, |n, bit| n << 1 | u8::from(*bit)))
        .collect();
    let data: Vec<u8> = (0..136).map(|at| codewords[(at % 68) * 2 + at / 68]).collect();
    assert_eq!(data[0] >> 4, 0b0100);
    let count = usize::from(data[0] << 4 | data[1] >> 4);
    (0..count).map(|at| data[1 + at] << 4 | data[2 + at] >> 4).collect()
}

#[test]
fn tokens_are_43_url_safe_characters_and_never_repeat() {
    let (first, second) = (pair::token().unwrap(), pair::token().unwrap());
    assert_eq!(first.text().len(), 43);
    assert!(first.text().bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    assert_ne!(first.text(), second.text());
}

#[test]
fn format_bits_for_mask_zero_are_the_standard_ones() {
    assert_eq!(matrix::format(0), 0x77c4);
    assert_eq!(matrix::format(7), 0x6976);
}

#[test]
fn codewords_pack_pad_and_refuse_what_does_not_fit() {
    let empty = qr::codewords(b"").unwrap();
    assert_eq!((&empty[..4], empty.len()), (&[0x40, 0x00, 0xec, 0x11][..], 136));
    assert_eq!(&qr::codewords(b"A").unwrap()[..3], &[0x40, 0x14, 0x10]);
    assert!(qr::codewords(&[b'x'; qr::CAPACITY]).is_ok());
    assert!(qr::codewords(&[b'x'; qr::CAPACITY + 1]).is_err());
}

#[test]
fn each_block_with_its_parity_divides_evenly() {
    let data = qr::codewords(b"http://192.0.2.7:7420/#token=abc").unwrap();
    let all = qr::interleave(&data);
    assert_eq!(all.len(), 172);
    for block in 0..2 {
        let mut whole: Vec<u8> = data[block * 68..][..68].to_vec();
        whole.extend((0..qr::PARITY).map(|at| all[136 + at * 2 + block]));
        assert_eq!(qr::remainder(&whole, &qr::generator()), [0; qr::PARITY]);
    }
    assert_eq!(qr::multiply(0x80, 2), 0x1d);
}

#[test]
fn the_drawn_code_decodes_to_the_pairing_link() {
    let secret = super::auth::Secret::new("Z".repeat(64)).unwrap();
    let longest = pair::link("[1234:5678:9abc:def0:1234:5678:9abc:def0]:65535", &secret);
    assert_eq!(longest.len(), 126);
    for link in [longest, pair::link("127.0.0.1:7420", &pair::token().unwrap())] {
        let lines = pair::rows(&qr::encode(link.as_bytes()).unwrap());
        assert_eq!(lines.len(), 25);
        assert!(lines[24].chars().all(|c| c == ' ' || c == '▀'));
        assert_eq!(decoded(&scanned(&lines)), link.as_bytes());
    }
}

#[test]
fn both_copies_of_the_format_name_the_mask_chosen() {
    let symbol = qr::encode(b"http://10.0.0.2:7420/#token=x").unwrap();
    let read = |copy: usize| {
        let bits = (0..15).map(|at| matrix::slots()[copy][at]);
        bits.enumerate()
            .fold(0u16, |format, (at, (x, y))| format | u16::from(symbol.dark[y][x]) << at)
    };
    let mask = ((read(0) ^ 0x5412) >> 10 & 7) as u8;
    assert_eq!((read(0), read(1)), (matrix::format(mask), matrix::format(mask)));
    assert!(symbol.dark[33][8], "the dark module");
}

#[test]
fn penalties_count_runs_squares_lookalikes_and_balance() {
    let light = [[false; SIZE]; SIZE];
    let runs = 2 * SIZE as u32 * (SIZE as u32 - 2);
    let squares = 3 * (SIZE as u32 - 1).pow(2);
    assert_eq!(matrix::penalty(&light), runs + squares + 100);
    let mut striped = [[false; SIZE]; SIZE];
    for (y, row) in striped.iter_mut().enumerate() {
        row.iter_mut().enumerate().for_each(|(x, module)| *module = (x + y) % 2 == 0);
    }
    assert_eq!(matrix::penalty(&striped), 0);
}

#[test]
fn wildcard_listeners_advertise_a_concrete_address() {
    let (named, _) = pair::advertised("0.0.0.0:7420".parse().unwrap());
    assert!(!named.starts_with("0.0.0.0") && named.ends_with(":7420"), "{named}");
    let (v6, _) = pair::advertised("[::1]:9".parse().unwrap());
    assert_eq!(v6, "[::1]:9");
}
