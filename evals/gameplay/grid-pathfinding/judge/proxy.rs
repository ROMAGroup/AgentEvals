//! What the hidden tests see as `pathfind`: the answer, in its own process.
mod wire;

pub fn find_path(grid: &[&str], start: (usize, usize), goal: (usize, usize)) -> Option<Vec<(usize, usize)>> {
    let grid: Vec<String> = grid.iter().map(|row| row.to_string()).collect();
    wire::call("find_path", (grid, start, goal))
}
