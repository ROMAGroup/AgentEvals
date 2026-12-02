use pathfind::find_path;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::time::Instant;

fn cost(b: u8) -> Option<u32> {
    match b {
        b'.' => Some(1),
        b'~' => Some(3),
        _ => None,
    }
}

/// Plain Dijkstra, used as ground truth.
fn best_cost(grid: &[String], s: (usize, usize), t: (usize, usize)) -> Option<u32> {
    let (h, w) = (grid.len(), grid[0].len());
    let mut dist = vec![u32::MAX; w * h];
    let mut heap = BinaryHeap::new();
    dist[s.1 * w + s.0] = 0;
    heap.push(Reverse((0u32, s)));
    while let Some(Reverse((d, (x, y)))) = heap.pop() {
        if (x, y) == t {
            return Some(d);
        }
        if d > dist[y * w + x] {
            continue;
        }
        let cand = [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)];
        for (nx, ny) in cand {
            if nx < w && ny < h {
                if let Some(c) = cost(grid[ny].as_bytes()[nx]) {
                    if d + c < dist[ny * w + nx] {
                        dist[ny * w + nx] = d + c;
                        heap.push(Reverse((d + c, (nx, ny))));
                    }
                }
            }
        }
    }
    None
}

fn path_cost(grid: &[String], path: &[(usize, usize)], s: (usize, usize), t: (usize, usize)) -> u32 {
    assert_eq!(path[0], s);
    assert_eq!(*path.last().unwrap(), t);
    let mut total = 0;
    for win in path.windows(2) {
        let ((ax, ay), (bx, by)) = (win[0], win[1]);
        assert_eq!(ax.abs_diff(bx) + ay.abs_diff(by), 1, "non-adjacent step");
        total += cost(grid[by].as_bytes()[bx]).expect("walked through a wall");
    }
    total
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn unit(&mut self) -> f64 {
        (self.next() % 1_000_000) as f64 / 1_000_000.0
    }
}

fn random_grid(rng: &mut Rng, w: usize, h: usize, wall: f64, water: f64) -> Vec<String> {
    (0..h)
        .map(|_| {
            (0..w)
                .map(|_| {
                    let r = rng.unit();
                    if r < wall { '#' } else if r < wall + water { '~' } else { '.' }
                })
                .collect()
        })
        .collect()
}

fn refs(g: &[String]) -> Vec<&str> {
    g.iter().map(|s| s.as_str()).collect()
}

fn owned(g: &[&str]) -> Vec<String> {
    g.iter().map(|s| s.to_string()).collect()
}

#[test]
fn straight_line() {
    assert_eq!(find_path(&["....."], (0, 0), (4, 0)), Some(vec![(0, 0), (1, 0), (2, 0), (3, 0), (4, 0)]));
}

#[test]
fn start_equals_goal() {
    assert_eq!(find_path(&["..."], (1, 0), (1, 0)), Some(vec![(1, 0)]));
}

#[test]
fn unreachable() {
    assert_eq!(find_path(&[".#."], (0, 0), (2, 0)), None);
}

#[test]
fn wall_endpoints() {
    assert_eq!(find_path(&["#.."], (0, 0), (2, 0)), None);
    assert_eq!(find_path(&["..#"], (0, 0), (2, 0)), None);
}

#[test]
fn off_grid() {
    assert_eq!(find_path(&["..."], (0, 0), (5, 0)), None);
}

#[test]
fn detours_around_water() {
    let g = [ "...", ".~.", "..." ];
    let p = find_path(&g, (1, 0), (1, 2)).unwrap();
    assert_eq!(path_cost(&owned(&g), &p, (1, 0), (1, 2)), 4);
}

#[test]
fn wades_when_cheaper() {
    let g = [ "#.#", "#~#", "#.#" ];
    let p = find_path(&g, (1, 0), (1, 2)).unwrap();
    assert_eq!(path_cost(&owned(&g), &p, (1, 0), (1, 2)), 4);
}

#[test]
fn random_grids_optimal() {
    let mut rng = Rng(1234);
    let mut checked = 0;
    for _ in 0..200 {
        let g = random_grid(&mut rng, 15, 12, 0.25, 0.15);
        let s = (rng.below(15), rng.below(12));
        let t = (rng.below(15), rng.below(12));
        let walls = g[s.1].as_bytes()[s.0] == b'#' || g[t.1].as_bytes()[t.0] == b'#';
        let want = if walls { None } else { best_cost(&g, s, t) };
        let got = find_path(&refs(&g), s, t);
        match want {
            None => assert_eq!(got, None),
            Some(c) => {
                assert_eq!(path_cost(&g, &got.expect("missed a reachable goal"), s, t), c);
                checked += 1;
            }
        }
    }
    assert!(checked > 50);
}

#[test]
fn large_grid_fast() {
    let mut rng = Rng(99);
    let mut g = random_grid(&mut rng, 200, 200, 0.2, 0.2);
    g[0].replace_range(0..1, ".");
    g[199].replace_range(199..200, ".");
    let t0 = Instant::now();
    let got = find_path(&refs(&g), (0, 0), (199, 199));
    assert!(t0.elapsed().as_secs_f64() < 2.0, "took {:?}", t0.elapsed());
    match best_cost(&g, (0, 0), (199, 199)) {
        None => assert_eq!(got, None),
        Some(c) => assert_eq!(path_cost(&g, &got.unwrap(), (0, 0), (199, 199)), c),
    }
}
