"""What the scripts that build outlines share. Neighbors share each border once."""

STEP = 100  # hundredths of a degree


def simplify(line, tolerance):
    """Ramer, Douglas and Peucker: leave out what lies near the line."""
    if len(line) < 3:
        return line
    (ax, ay), (bx, by) = line[0], line[-1]
    dx, dy = bx - ax, by - ay
    length = (dx * dx + dy * dy) ** 0.5
    far, at = -1.0, 0
    for n in range(1, len(line) - 1):
        px, py = line[n][0] - ax, line[n][1] - ay
        d = abs(px * dy - py * dx) / length if length else (px * px + py * py) ** 0.5
        if d > far:
            far, at = d, n
    if far <= tolerance:
        return [line[0], line[-1]]
    return simplify(line[: at + 1], tolerance)[:-1] + simplify(line[at:], tolerance)


def build(features, tolerance, keep):
    """Arcs, and for each area its rings as numbers of arcs, ~n when backwards."""
    areas = []
    near = {}
    for props, geometry in features:
        polygons = geometry["coordinates"] if geometry["type"] == "MultiPolygon" else [geometry["coordinates"]]
        rings = []
        for polygon in polygons:
            for ring in polygon:
                points = []
                for lon, lat in ring:
                    p = (round(lon * STEP), round(lat * STEP))
                    if not points or points[-1] != p:
                        points.append(p)
                if points[0] == points[-1]:
                    points.pop()
                if len(points) < 3:
                    continue
                area = abs(sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(points, points[1:] + points[:1]))) / 2
                rings.append((area, points))
        if not rings:
            continue
        biggest = max(area for area, _ in rings)
        rings = [points for area, points in rings if area >= keep or area == biggest]
        for points in rings:
            for n, p in enumerate(points):
                near.setdefault(p, set()).add(frozenset((points[n - 1], points[(n + 1) % len(points)])))
        areas.append((props, rings))
    arcs, known, whole = [], {}, []
    out = []
    for props, rings in areas:
        numbers = []
        for points in rings:
            nodes = [n for n, p in enumerate(points) if len(near[p]) > 1]
            start = nodes[0] if nodes else points.index(min(points))
            turned = points[start:] + points[:start]
            turned.append(turned[0])
            cuts = [n for n, p in enumerate(turned) if n in (0, len(turned) - 1) or len(near[p]) > 1]
            ring = []
            for a, b in zip(cuts, cuts[1:]):
                arc = tuple(turned[a : b + 1])
                if arc in known:
                    ring.append(known[arc])
                elif arc[::-1] in known:
                    ring.append(~known[arc[::-1]])
                else:
                    known[arc] = len(arcs)
                    ring.append(len(arcs))
                    whole.append(list(arc))
                    # A closed arc would shrink to nothing between equal ends.
                    if arc[0] == arc[-1]:
                        half = len(arc) // 2
                        loop = simplify(list(arc[: half + 1]), tolerance)[:-1] + simplify(list(arc[half:]), tolerance)
                        arcs.append(loop if len(loop) > 3 else list(arc))
                    else:
                        arcs.append(simplify(list(arc), tolerance))
            # A small area between few others can shrink to a line. It keeps every point.
            if sum(len(arcs[n if n >= 0 else ~n]) - 1 for n in ring) < 3:
                for n in ring:
                    arcs[n if n >= 0 else ~n] = whole[n if n >= 0 else ~n]
            numbers.append(ring)
        out.append((props, numbers))
    return arcs, out


def packed(arcs):
    lines = []
    for arc in arcs:
        prev, line = (0, 0), []
        for p in arc:
            line += [p[0] - prev[0], p[1] - prev[1]]
            prev = p
        lines.append(",".join(map(str, line)))
    return ";".join(lines)
