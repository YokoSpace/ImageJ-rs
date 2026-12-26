use super::{neighbors, MaximaAnalysis, LISTED, MAX_AREA};
const ELIMINATED: u8 = 64;
struct Grid {
    w: usize,
    h: usize,
}
impl Grid {
    fn ring(&self, i: usize) -> [Option<usize>; 8] {
        let (x, y) = (i % self.w, i / self.w);
        [
            (0, -1),
            (1, -1),
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
        ]
        .map(|(dx, dy)| {
            let x = x.checked_add_signed(dx)?;
            let y = y.checked_add_signed(dy)?;
            (x < self.w && y < self.h).then(|| y * self.w + x)
        })
    }
    fn edge(&self, i: usize) -> bool {
        i < self.w || i >= self.w * (self.h - 1) || i % self.w == 0 || i % self.w == self.w - 1
    }

    fn lower_peaks(&self, p: &mut [u8], types: &mut [u8], seeds: &[usize]) {
        let mut q = Vec::new();
        for &seed in seeds.iter().rev() {
            if types[seed] & (MAX_AREA | ELIMINATED) != 0 {
                continue;
            }
            q.clear();
            q.push(seed);
            types[seed] |= LISTED;
            let mut last = 1;
            let mut saddle = 0;
            'levels: for l in (0..=p[seed]).rev() {
                last = q.len();
                let mut k = 0;
                while k < q.len() {
                    for j in neighbors(q[k], self.w, self.h) {
                        if types[j] & LISTED != 0 {
                            continue;
                        }
                        if types[j] & MAX_AREA != 0 || (types[j] & ELIMINATED != 0 && p[j] >= l) {
                            saddle = l;
                            break 'levels;
                        }
                        if p[j] >= l && types[j] & ELIMINATED == 0 {
                            types[j] |= LISTED;
                            q.push(j)
                        }
                    }
                    k += 1;
                }
            }
            for &j in &q {
                types[j] &= !LISTED
            }
            for &j in &q[..last] {
                p[j] = saddle;
                types[j] |= ELIMINATED
            }
        }
    }

    fn flood(&self, p: &mut [u8]) {
        let mut levels = vec![Vec::new(); 255];
        for (i, &v) in p.iter().enumerate() {
            if v > 0 && v < 255 {
                levels[v as usize].push(i)
            }
        }
        let fate: [u8; 256] = std::array::from_fn(|i| {
            let mask = i as u8;
            let axial = mask & 0x55;
            let expanded = mask | axial.rotate_left(1) | axial.rotate_right(1);
            if (expanded ^ expanded.rotate_left(1)).count_ones() >= 4 {
                0
            } else {
                mask.rotate_left(4)
            }
        });
        let mut changes = Vec::new();
        for level in (1..255).rev() {
            let mut remaining = std::mem::take(&mut levels[level]);
            let mut idle = 0;
            for d in [7, 3, 1, 5, 0, 4, 2, 6].into_iter().cycle() {
                if remaining.is_empty() || idle > 8 {
                    break;
                }
                changes.clear();
                remaining.retain(|&i| {
                    let mut mask = 0;
                    for (bit, j) in self.ring(i).into_iter().enumerate() {
                        if j.is_some_and(|j| p[j] == 255) {
                            mask |= 1 << bit
                        }
                    }
                    if fate[mask] & (1 << d) != 0 {
                        changes.push(i);
                        false
                    } else {
                        true
                    }
                });
                // Each directional pass observes only the previous pass's pixels.
                if !changes.is_empty() {
                    idle = 0;
                    for &i in &changes {
                        p[i] = 255
                    }
                }
                idle += 1;
            }
            if level > 1 && !remaining.is_empty() {
                let next = (2..level)
                    .rev()
                    .find(|&l| !levels[l].is_empty())
                    .unwrap_or(1);
                levels[next].extend(
                    remaining.into_iter().filter(|&i| {
                        self.edge(i) || neighbors(i, self.w, self.h).any(|j| p[j] == 0)
                    }),
                );
            }
        }
    }

    fn radii(&self, p: &[u8], i: usize) -> u32 {
        let mut prev = true;
        let mut bits = 0u8;
        for (d, j) in self.ring(i).into_iter().enumerate() {
            prev = j.is_none_or(|j| p[j] != 255 && (d % 2 == 0 || prev));
            if prev {
                bits |= 1 << d
            }
        }
        (bits & !bits.rotate_left(1)).count_ones()
    }
    fn trim(&self, p: &mut [u8]) {
        for i in 0..p.len() {
            if p[i] == 0 || p[i] == 255 {
                continue;
            }
            let mut j = i;
            loop {
                let n = self.radii(p, j);
                if n > 1 {
                    break;
                }
                p[j] = 255;
                if n == 0 {
                    break;
                }
                let Some(k) = self
                    .ring(j)
                    .into_iter()
                    .step_by(2)
                    .flatten()
                    .find(|&k| p[k] != 0 && p[k] != 255 && self.radii(p, k) <= 1)
                else {
                    break;
                };
                j = k;
            }
        }
    }
}
impl MaximaAnalysis {
    pub fn segmented(mut self, width: usize, exclude: bool) -> Vec<u8> {
        let grid = Grid {
            w: width,
            h: self.values.len() / width,
        };
        let min = self.threshold.unwrap_or(self.global_min as f64);
        let range = self.global_max as f64 - min;
        let offset = min - range * (0.5 / 253. - 1e-6);
        let factor = 253. / range;
        let mut p: Vec<u8> = self
            .values
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                if self.threshold.is_some_and(|t| (v as f64) < t) {
                    0
                } else if self.types[i] & MAX_AREA != 0 {
                    255
                } else {
                    1 + (((v as f64 - offset) * factor + 0.5).floor() as u8).min(253)
                }
            })
            .collect();
        grid.lower_peaks(&mut p, &mut self.types, &self.candidates);
        grid.flood(&mut p);
        grid.trim(&mut p);
        for v in &mut p {
            if *v != 255 {
                *v = 0
            }
        }
        if exclude {
            let mut q = vec![];
            for i in 0..p.len() {
                if grid.edge(i) && self.types[i] & MAX_AREA != 0 && p[i] == 255 {
                    q.push(i);
                    p[i] = 0;
                    while let Some(k) = q.pop() {
                        for j in neighbors(k, grid.w, grid.h) {
                            if p[j] == 255 {
                                p[j] = 0;
                                q.push(j)
                            }
                        }
                    }
                }
            }
        }
        p
    }
}
