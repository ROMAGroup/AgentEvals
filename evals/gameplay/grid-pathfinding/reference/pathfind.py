import heapq

COST = {".": 1, "~": 3}


def find_path(grid, start, goal):
    h, w = len(grid), len(grid[0]) if grid else 0

    def ok(p):
        x, y = p
        return 0 <= x < w and 0 <= y < h and grid[y][x] in COST

    if not ok(start) or not ok(goal):
        return None
    if start == goal:
        return [start]
    gx, gy = goal
    dist = {start: 0}
    prev = {}
    heap = [(abs(start[0] - gx) + abs(start[1] - gy), 0, start)]
    while heap:
        _, d, cur = heapq.heappop(heap)
        if cur == goal:
            path = [cur]
            while cur in prev:
                cur = prev[cur]
                path.append(cur)
            return path[::-1]
        if d > dist[cur]:
            continue
        x, y = cur
        for nxt in ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)):
            if not ok(nxt):
                continue
            nd = d + COST[grid[nxt[1]][nxt[0]]]
            if nd < dist.get(nxt, float("inf")):
                dist[nxt] = nd
                prev[nxt] = cur
                heapq.heappush(heap, (nd + abs(nxt[0] - gx) + abs(nxt[1] - gy), nd, nxt))
    return None
