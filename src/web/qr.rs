//! The codewords of one fixed QR code, Model 2 version 6 at level L, which
//! holds a pairing link in byte mode: the data, packed and padded, split into
//! two blocks, each with the Reed–Solomon parity that corrects it.
use anyhow::{Result, ensure};

use super::matrix::{self, Symbol};

/// The most bytes the code holds.
pub(super) const CAPACITY: usize = 134;
const DATA: usize = 136;
const BLOCK: usize = 68;
pub(super) const PARITY: usize = 18;

pub(super) fn encode(text: &[u8]) -> Result<Symbol> {
    Ok(matrix::build(&interleave(&codewords(text)?)))
}

/// Bits most significant first.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn push(&mut self, value: u32, count: usize) {
        self.0.extend((0..count).rev().map(|at| value >> at & 1 == 1));
    }

    fn bytes(&self) -> Vec<u8> {
        let byte = |bits: &[bool]| bits.iter().fold(0, |byte, bit| byte << 1 | u8::from(*bit));
        self.0.chunks(8).map(byte).collect()
    }
}

/// The data codewords: the byte mode indicator, the count, the bytes, up to
/// four zero bits to end them and more to the byte, then padding.
pub(super) fn codewords(text: &[u8]) -> Result<Vec<u8>> {
    ensure!(text.len() <= CAPACITY, "{} bytes are more than the code holds", text.len());
    let mut bits = Bits::default();
    bits.push(0b0100, 4);
    bits.push(text.len() as u32, 8);
    text.iter().for_each(|byte| bits.push(u32::from(*byte), 8));
    bits.push(0, (DATA * 8 - bits.0.len()).min(4));
    bits.push(0, (8 - bits.0.len() % 8) % 8);
    let mut bytes = bits.bytes();
    let pads = [0xec, 0x11].into_iter().cycle();
    bytes.extend(pads.take(DATA - bytes.len()));
    Ok(bytes)
}

/// The product of two elements of GF(256), modulo x^8 + x^4 + x^3 + x^2 + 1.
pub(super) fn multiply(x: u8, y: u8) -> u8 {
    let mut product: u16 = 0;
    for at in (0..8).rev() {
        product = (product << 1) ^ ((product >> 7) * 0x11d);
        product ^= u16::from(y >> at & 1) * u16::from(x);
    }
    product as u8
}

/// The generator polynomial, the product of (x + 2^i) for i below 18: its
/// coefficients from the highest power down, without the leading one.
pub(super) fn generator() -> [u8; PARITY] {
    let mut coefficients = [0; PARITY];
    coefficients[PARITY - 1] = 1;
    let mut root = 1;
    for _ in 0..PARITY {
        for at in 0..PARITY {
            coefficients[at] = multiply(coefficients[at], root);
            if at + 1 < PARITY {
                coefficients[at] ^= coefficients[at + 1];
            }
        }
        root = multiply(root, 2);
    }
    coefficients
}

/// The remainder of the data, times x^18, divided by the generator.
pub(super) fn remainder(data: &[u8], generator: &[u8; PARITY]) -> [u8; PARITY] {
    let mut remainder = [0; PARITY];
    for byte in data {
        let factor = byte ^ remainder[0];
        remainder.rotate_left(1);
        remainder[PARITY - 1] = 0;
        for (term, coefficient) in remainder.iter_mut().zip(generator) {
            *term ^= multiply(*coefficient, factor);
        }
    }
    remainder
}

/// Both blocks' data a byte of each at a time, then their parity likewise.
pub(super) fn interleave(data: &[u8]) -> Vec<u8> {
    let generator = generator();
    let blocks: Vec<&[u8]> = data.chunks(BLOCK).collect();
    let parity: Vec<[u8; PARITY]> =
        blocks.iter().map(|block| remainder(block, &generator)).collect();
    let data = (0..BLOCK).flat_map(|at| blocks.iter().map(move |block| block[at]));
    let parity = (0..PARITY).flat_map(|at| parity.iter().map(move |block| block[at]));
    data.chain(parity).collect()
}
