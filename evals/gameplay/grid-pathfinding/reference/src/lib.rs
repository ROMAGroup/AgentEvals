use std::cmp::Reverse;
use std::collections::BinaryHeap;

fn cost(b: u8) -> Option<u32> {
    match b {
        b'.' => Some(1),
        b'~' => Some(3),
        _ => None,
    }
}

pub fn find_path(grid: &[&str], start: (usize, usize), goal: (usize, usize)) -> Option<Vec<(usize, usize)>> {
    let h = grid.len();
    let w = grid.first().map_or(0, |r| r.len());
    let tile = |(x, y): (usize, usize)| -> Option<u32> {
        if x < w && y < h { cost(grid[y].as_bytes()[x]) } else { None }
    };
    tile(start)?;
    tile(goal)?;
    if start == goal {
        return Some(vec![start]);
    }
    let idx = |(x, y): (usize, usize)| y * w + x;
    let heur = |(x, y): (usize, usize)| (x.abs_diff(goal.0) + y.abs_diff(goal.1)) as u32;
    let mut dist = vec![u32::MAX; w * h];
    let mut prev = vec![usize::MAX; w * h];
    let mut heap = BinaryHeap::new();
    dist[idx(start)] = 0;
    heap.push(Reverse((heur(start), 0u32, start)));
    while let Some(Reverse((_, d, cur))) = heap.pop() {
        if cur == goal {
            let mut path = vec![cur];
            let mut i = idx(cur);
            while prev[i] != usize::MAX {
                i = prev[i];
                path.push((i % w, i / w));
            }
            path.reverse();
            return Some(path);
        }
        if d > dist[idx(cur)] {
            continue;
        }
        let (x, y) = cur;
        let mut next = vec![(x + 1, y), (x, y + 1)];
        if x > 0 { next.push((x - 1, y)); }
        if y > 0 { next.push((x, y - 1)); }
        for n in next {
            if let Some(c) = tile(n) {
                let nd = d + c;
                if nd < dist[idx(n)] {
                    dist[idx(n)] = nd;
                    prev[idx(n)] = idx(cur);
                    heap.push(Reverse((nd + heur(n), nd, n)));
                }
            }
        }
    }
    None
}
