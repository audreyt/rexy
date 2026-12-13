//! The 41 by 41 modules of the code: its finders, timing, alignment and format
//! cells, the codewords laid in a zigzag around them, and the mask that leaves
//! the fewest patterns a scanner could mistake. x runs right and y down.
use std::array;

pub(super) const SIZE: usize = 41;

type Modules = [[bool; SIZE]; SIZE];

/// A finished code: whether each module, by row and then column, is dark.
pub(super) struct Symbol {
    pub dark: Modules,
}

struct Grid {
    dark: Modules,
    /// Modules of the patterns and the format, which no data or mask touches.
    reserved: Modules,
}

impl Grid {
    fn set(&mut self, x: usize, y: usize, dark: bool) {
        self.dark[y][x] = dark;
        self.reserved[y][x] = true;
    }

    fn patterns() -> Self {
        let mut grid = Self { dark: [[false; SIZE]; SIZE], reserved: [[false; SIZE]; SIZE] };
        for at in 0..SIZE {
            grid.set(6, at, at % 2 == 0);
            grid.set(at, 6, at % 2 == 0);
        }
        for (x, y) in [(3, 3), (37, 3), (3, 37)] {
            grid.square((x, y), 4, |radius| radius != 2 && radius != 4);
        }
        grid.square((34, 34), 2, |radius| radius != 1);
        for (x, y) in slots().into_iter().flatten() {
            grid.set(x, y, false);
        }
        grid.set(8, 33, true);
        grid
    }

    /// Rings around a center, out to `reach`, dark as `dark` says of each
    /// distance: those that fall outside the code are left out.
    fn square(&mut self, (x, y): (usize, usize), reach: isize, dark: impl Fn(isize) -> bool) {
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let (x, y) = (x as isize + dx, y as isize + dy);
                if (0..SIZE as isize).contains(&x) && (0..SIZE as isize).contains(&y) {
                    self.set(x as usize, y as usize, dark(dx.abs().max(dy.abs())));
                }
            }
        }
    }

    /// Each column pair from the right, up the first and down the next and
    /// so on, skipping the timing column: the codewords' bits, then light.
    fn place(&mut self, codewords: &[u8]) {
        let mut bit = 0;
        let mut right = SIZE as isize - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            let upward = (right + 1) & 2 == 0;
            for vertical in 0..SIZE {
                let y = if upward { SIZE - 1 - vertical } else { vertical };
                for x in [right as usize, right as usize - 1] {
                    if !self.reserved[y][x] {
                        let byte = codewords.get(bit / 8).copied().unwrap_or(0);
                        self.dark[y][x] = byte >> (7 - bit % 8) & 1 == 1;
                        bit += 1;
                    }
                }
            }
            right -= 2;
        }
    }

    fn masked(&self, mask: u8) -> Modules {
        let mut dark = self.dark;
        for (y, x) in (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (y, x))) {
            dark[y][x] ^= !self.reserved[y][x] && flips(mask, x, y);
        }
        let format = format(mask);
        for slots in slots() {
            for (at, (x, y)) in slots.into_iter().enumerate() {
                dark[y][x] = format >> at & 1 == 1;
            }
        }
        dark
    }
}

pub(super) fn build(codewords: &[u8]) -> Symbol {
    let mut grid = Grid::patterns();
    grid.place(codewords);
    let first = grid.masked(0);
    let mut best = (penalty(&first), first);
    for mask in 1..8 {
        let dark = grid.masked(mask);
        let score = penalty(&dark);
        if score < best.0 {
            best = (score, dark);
        }
    }
    Symbol { dark: best.1 }
}

/// Whether a mask turns over the module at x, y.
pub(super) fn flips(mask: u8, x: usize, y: usize) -> bool {
    let xy = x * y;
    0 == match mask {
        0 => (x + y) % 2,
        1 => y % 2,
        2 => x % 3,
        3 => (x + y) % 3,
        4 => (y / 2 + x / 3) % 2,
        5 => xy % 2 + xy % 3,
        6 => (xy % 2 + xy % 3) % 2,
        _ => ((x + y) % 2 + xy % 3) % 2,
    }
}

/// The fifteen format bits for level L and a mask, BCH coded and masked.
pub(super) fn format(mask: u8) -> u16 {
    let data = 8 | u32::from(mask);
    let mut remainder = data;
    for _ in 0..10 {
        remainder = (remainder << 1) ^ ((remainder >> 9) * 0x537);
    }
    ((data << 10 | remainder) ^ 0x5412) as u16
}

/// Where the format bits go, least significant first: around the top left
/// finder, and again beside the other two.
pub(super) fn slots() -> [[(usize, usize); 15]; 2] {
    let near = array::from_fn(|at| match at {
        0..=5 => (8, at),
        6 => (8, 7),
        7 => (8, 8),
        8 => (7, 8),
        _ => (14 - at, 8),
    });
    let far = array::from_fn(|at| if at < 8 { (SIZE - 1 - at, 8) } else { (8, SIZE - 15 + at) });
    [near, far]
}

/// What a scanner would make of the modules' patterns, the lower the better:
/// long runs, solid squares, finder lookalikes and too much of either shade.
pub(super) fn penalty(dark: &Modules) -> u32 {
    const LOOKALIKES: [[bool; 11]; 2] = [
        [true, false, true, true, true, false, true, false, false, false, false],
        [false, false, false, false, true, false, true, true, true, false, true],
    ];
    let rows = dark.iter().map(|row| row.to_vec());
    let columns = (0..SIZE).map(|x| dark.iter().map(|row| row[x]).collect::<Vec<_>>());
    let mut score = 0;
    for line in rows.chain(columns) {
        for run in line.chunk_by(|a, b| a == b).map(<[bool]>::len).filter(|run| *run >= 5) {
            score += run as u32 - 2;
        }
        let lookalike = |window: &&[bool]| LOOKALIKES.iter().any(|pattern| pattern[..] == **window);
        score += 40 * line.windows(11).filter(lookalike).count() as u32;
    }
    for (y, x) in (0..SIZE - 1).flat_map(|y| (0..SIZE - 1).map(move |x| (y, x))) {
        let corner = dark[y][x];
        if [dark[y][x + 1], dark[y + 1][x], dark[y + 1][x + 1]]
            .iter()
            .all(|module| *module == corner)
        {
            score += 3;
        }
    }
    let total = SIZE * SIZE;
    let shaded = dark.iter().flatten().filter(|module| **module).count();
    score + 10 * ((20 * shaded).abs_diff(10 * total) / total) as u32
}
