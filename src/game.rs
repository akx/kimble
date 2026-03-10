use std::sync::atomic::{AtomicU64, Ordering};

pub const NUM_PLAYERS: usize = 4;
pub const PEGS_PER_PLAYER: usize = 4;

const START_POS: [u8; NUM_PLAYERS] = [0, 7, 14, 21];

const HOME: u8 = 0;
const BOARD_BASE: u8 = 1;
const FINISH_BASE: u8 = 29;
const FINISHED: u8 = 33;
const ALL_FINISHED: u32 = u32::from_ne_bytes([FINISHED; 4]);

/// MOVE_LUT[player * 6 + (roll-1)][peg_state] = destination encoding (0 = can't move).
/// Flat 2D layout for a single indexed access per peg.
const MOVE_LUT: [[u8; 34]; 24] = build_move_lut();

const fn build_move_lut() -> [[u8; 34]; 24] {
    let mut lut = [[0u8; 34]; 24];
    let sp: [u8; 4] = [0, 7, 14, 21];

    let mut p = 0;
    while p < 4 {
        let mut r = 0u8;
        while r < 6 {
            let roll = r + 1;
            let row = p * 6 + r as usize;
            let mut s = 0u8;
            while s < 34 {
                let dest = if s == 0 {
                    if roll == 6 { 1 + sp[p] } else { 0 }
                } else if s >= 1 && s <= 28 {
                    let pos = s - 1;
                    let dist = if pos >= sp[p] { pos - sp[p] } else { pos + 28 - sp[p] };
                    let nd = dist + roll;
                    if nd < 28 {
                        let sum = sp[p] + nd;
                        1 + if sum >= 28 { sum - 28 } else { sum }
                    } else if nd < 32 {
                        29 + (nd - 28)
                    } else if nd == 32 {
                        33
                    } else {
                        0
                    }
                } else if s >= 29 && s <= 32 {
                    let slot = s - 29;
                    let ns = slot + roll;
                    if ns < 4 { 29 + ns } else if ns == 4 { 33 } else { 0 }
                } else {
                    0
                };
                lut[row][s as usize] = dest;
                s += 1;
            }
            r += 1;
        }
        p += 1;
    }
    lut
}

#[repr(C, align(64))]
pub struct SharedStats {
    pub games: AtomicU64,
    pub turns: AtomicU64,
    pub wins: [AtomicU64; NUM_PLAYERS],
    pub eats: [AtomicU64; NUM_PLAYERS],
    pub eaten: [AtomicU64; NUM_PLAYERS],
}

impl Default for SharedStats {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedStats {
    pub fn new() -> Self {
        Self {
            games: AtomicU64::new(0),
            turns: AtomicU64::new(0),
            wins: std::array::from_fn(|_| AtomicU64::new(0)),
            eats: std::array::from_fn(|_| AtomicU64::new(0)),
            eaten: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }
}

struct Rng(u64);

impl Rng {
    fn new() -> Self {
        let mut buf = [0u8; 8];
        getrandom::fill(&mut buf).unwrap();
        let mut seed = u64::from_le_bytes(buf);
        if seed == 0 {
            seed = 0xdeadbeefcafe1234;
        }
        Self(seed)
    }

    #[inline(always)]
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    #[inline(always)]
    fn roll_and_extra(&mut self) -> (u8, u32) {
        let x = self.next();
        let die = ((x as u32 as u64 * 6) >> 32) as u8 + 1;
        let hi = (x >> 32) as u32;
        (die, hi)
    }
}

pub struct Simulator {
    pegs: [[u8; PEGS_PER_PLAYER]; NUM_PLAYERS],
    board: [u8; 28],
    /// Combined occupancy bitmap: bit i set = board position i has any peg.
    occ: u32,
    rng: Rng,
}

impl Default for Simulator {
    fn default() -> Self {
        Self::new()
    }
}

impl Simulator {
    pub fn new() -> Self {
        Self {
            pegs: [[HOME; PEGS_PER_PLAYER]; NUM_PLAYERS],
            board: [0; 28],
            occ: 0,
            rng: Rng::new(),
        }
    }

    pub fn simulate_batch(
        &mut self,
        count: usize,
        aggressiveness: &[u8; NUM_PLAYERS],
        stats: &SharedStats,
    ) {
        let mut wins = [0u64; NUM_PLAYERS];
        let mut eats = [0u64; NUM_PLAYERS];
        let mut eaten = [0u64; NUM_PLAYERS];
        let mut total_turns = 0u64;

        for _ in 0..count {
            let (winner, turns, game_eats, game_eaten) = self.simulate_one(aggressiveness);
            wins[winner as usize] += 1;
            total_turns += turns as u64;
            eats[0] += (game_eats & 0xFF) as u64;
            eats[1] += ((game_eats >> 8) & 0xFF) as u64;
            eats[2] += ((game_eats >> 16) & 0xFF) as u64;
            eats[3] += (game_eats >> 24) as u64;
            eaten[0] += (game_eaten & 0xFF) as u64;
            eaten[1] += ((game_eaten >> 8) & 0xFF) as u64;
            eaten[2] += ((game_eaten >> 16) & 0xFF) as u64;
            eaten[3] += (game_eaten >> 24) as u64;
        }

        stats.games.fetch_add(count as u64, Ordering::Relaxed);
        stats.turns.fetch_add(total_turns, Ordering::Relaxed);
        for p in 0..NUM_PLAYERS {
            stats.wins[p].fetch_add(wins[p], Ordering::Relaxed);
            stats.eats[p].fetch_add(eats[p], Ordering::Relaxed);
            stats.eaten[p].fetch_add(eaten[p], Ordering::Relaxed);
        }
    }

    #[inline(always)]
    fn simulate_one(&mut self, aggressiveness: &[u8; NUM_PLAYERS]) -> (u8, u32, u32, u32) {
        self.pegs = [[HOME; PEGS_PER_PLAYER]; NUM_PLAYERS];
        self.board = [0; 28];
        self.occ = 0;

        let mut packed_eats: u32 = 0;
        let mut packed_eaten: u32 = 0;
        let mut current_player: u8 = 0;
        let mut turn_count: u32 = 0;

        let mut eat_moves = [0u16; 4];
        let mut safe_moves = [0u16; 4];

        loop {
            turn_count += 1;
            let player = current_player as usize;
            let (roll, extra) = self.rng.roll_and_extra();

            let player_pegs = self.pegs[player];
            let packed_pegs = u32::from_ne_bytes(player_pegs);

            // Fast path: all pegs at home, can only move on a 6
            if packed_pegs == 0 {
                if roll == 6 {
                    let start = START_POS[player];
                    let bit = 1u32 << start;
                    if self.occ & bit == 0 {
                        self.pegs[player][0] = BOARD_BASE + start;
                        self.board[start as usize] = (player << 2) as u8 + 1;
                        self.occ |= bit;
                    } else {
                        let occ_val = self.board[start as usize];
                        let occ_player = ((occ_val - 1) >> 2) as usize;
                        if occ_player != player {
                            let aggro = aggressiveness[player];
                            let aggro_roll = ((extra as u64 * 100) >> 32) as u8;
                            if aggro >= 100 || (aggro > 0 && aggro_roll < aggro) {
                                let victim_i = ((occ_val - 1) & 3) as usize;
                                self.pegs[occ_player][victim_i] = HOME;
                                self.pegs[player][0] = BOARD_BASE + start;
                                self.board[start as usize] = (player << 2) as u8 + 1;
                                // occ bit stays set (position still occupied, just by us now)
                                packed_eats += 1 << (player * 8);
                                packed_eaten += 1 << (occ_player * 8);
                            }
                        }
                    }
                }
                if roll != 6 {
                    current_player = if current_player == 3 { 0 } else { current_player + 1 };
                }
                continue;
            }

            let mut num_eat = 0u32;
            let mut num_safe = 0u32;
            let lut_row = &MOVE_LUT[player * 6 + (roll - 1) as usize];
            let occ_snap = self.occ;

            for i in 0..PEGS_PER_PLAYER {
                let dest = lut_row[player_pegs[i] as usize];
                if dest == 0 {
                    continue;
                }
                if (BOARD_BASE..FINISH_BASE).contains(&dest) {
                    let bit = 1u32 << (dest - BOARD_BASE);
                    if occ_snap & bit == 0 {
                        // Empty square — safe move
                        safe_moves[num_safe as usize] = (i as u16) << 8 | dest as u16;
                        num_safe += 1;
                    } else {
                        // Occupied — check identity via board array
                        let occ_player = (self.board[(dest - BOARD_BASE) as usize] - 1) >> 2;
                        if occ_player as usize != player {
                            eat_moves[num_eat as usize] = (i as u16) << 8 | dest as u16;
                            num_eat += 1;
                        }
                    }
                } else if dest == FINISHED || !Self::has_encoded(&player_pegs, dest) {
                    safe_moves[num_safe as usize] = (i as u16) << 8 | dest as u16;
                    num_safe += 1;
                }
            }

            if (num_eat | num_safe) != 0 {
                let aggro = aggressiveness[player];
                let aggro_roll = ((extra as u64 * 100) >> 32) as u8;
                let move_rand = extra & 0xFFFF ;

                let packed = if num_eat > 0
                    && (aggro >= 100 || (aggro > 0 && aggro_roll < aggro))
                {
                    eat_moves[if num_eat == 1 {
                        0
                    } else {
                        ((move_rand as u64 * num_eat as u64) >> 16) as usize
                    }]
                } else if num_safe > 0 {
                    safe_moves[if num_safe == 1 {
                        0
                    } else {
                        ((move_rand as u64 * num_safe as u64) >> 16) as usize
                    }]
                } else {
                    eat_moves[if num_eat == 1 {
                        0
                    } else {
                        ((move_rand as u64 * num_eat as u64) >> 16) as usize
                    }]
                };

                let peg_idx = (packed >> 8) as usize;
                let new_enc = packed as u8;
                let old_enc = self.pegs[player][peg_idx];

                // Clear old board position
                if (BOARD_BASE..FINISH_BASE).contains(&old_enc) {
                    let old_pos = (old_enc - BOARD_BASE) as usize;
                    self.board[old_pos] = 0;
                    self.occ &= !(1u32 << old_pos);
                }

                // Place at new position
                if (BOARD_BASE..FINISH_BASE).contains(&new_enc) {
                    let new_pos = (new_enc - BOARD_BASE) as usize;
                    let occ_val = self.board[new_pos];
                    if occ_val != 0 {
                        let v = occ_val - 1;
                        let victim_p = (v >> 2) as usize;
                        let victim_i = (v & 3) as usize;
                        self.pegs[victim_p][victim_i] = HOME;
                        packed_eats += 1 << (player * 8);
                        packed_eaten += 1 << (victim_p * 8);
                    }
                    self.board[new_pos] = ((player << 2) | peg_idx) as u8 + 1;
                    self.occ |= 1u32 << new_pos;
                }

                self.pegs[player][peg_idx] = new_enc;
            }

            let pp = &self.pegs[player];
            if u32::from_ne_bytes([pp[0], pp[1], pp[2], pp[3]]) == ALL_FINISHED {
                return (current_player, turn_count, packed_eats, packed_eaten);
            }

            if roll != 6 {
                current_player = if current_player == 3 { 0 } else { current_player + 1 };
            }
        }
    }

    #[inline(always)]
    fn has_encoded(pegs: &[u8; PEGS_PER_PLAYER], enc: u8) -> bool {
        pegs[0] == enc || pegs[1] == enc || pegs[2] == enc || pegs[3] == enc
    }
}
