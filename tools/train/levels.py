"""The reading model of many levels (T3.4t2; K132, K134; docs/mimari/okuyan-model-olcek.md "3."): the query's work
does not grow with the scene, and the numbers the model is given do not carry the scene's size.

The scene is sorted once it is loaded (the core's reading order, `tetra::reading`; the training data's `read_*.npy`):
its faces by the Morton code of their boxes' centres, each face's triangles side by side. The reading array is cut into
groups: a leaf group is a run of `leaf` triangles, a group of a level above a run of `members` groups of the level below,
up to a top level of at most `top` groups. Every group is a run of the reading array.

The note (K117) is written once a scene, from the bottom up, and sees no camera. A leaf group's vector is written from
its triangles: each corner relative to the group's box (less its centre, over its unit, the box's longest side) and two
marks, whether the triangle is of the face and of the object of the one before it in the reading array. A group above is
written from its members' short vectors and each member's box relative to its own. The writer of the levels above is
one: a scene of more levels uses the same weights. A group may hold fewer members than the most (training's deep note,
`deep`): the slots left are marked empty.

A query starts from the camera's row and the rows of the top level's groups. Every number of a row is in the query's
frame: a point less the eye, turned into the camera's right, up and forward axes, over the scene's unit. A group's row is
its note's vector and its box seen so (its 8 corners), with the eye in the group's own frame (less the box's centre,
over its unit). A read triangle is its three corners seen so and its two marks; a face's row is the sum of its read
triangles'. The camera's row has the view's angle and aspect and the camera's three axes in the scene's axes: the turn
between the note's frame and the query's. No count, no order number, no place in the array, no place in the scene.

A query runs in rounds. After a pass of the layers over the rows: each row of a group above the leaves that is not open
yet decides whether it opens (its members are rows from the next pass on); each leaf group's row asks, a triangle of its
own at a time, whether it is read; each read face asks for nothing, the rest of its face, its neighbours in the reading
array or the rest of its object; once something was read, the camera's row decides whether the view is done. A view
that opens nothing and reads nothing new is done. The rounds are the levels and `extra` more. What is asked for is read
up to `cap` triangles a view, past it in the model's own order. Nothing is written by hand for any decision: no test of a
box against the view, no ordering by distance (K110, K113, K132).

The score (K113, K131): the accuracy term as the visible-weighted reading model's (a visible face's loss over the view's
visible weight, a hidden one's over the scene's), less the work's weight times the work over the view's visible
triangles (at least `work_floor`): the triangles read, and `compute` times the passes of the read faces and of the group
rows, a pass counted as a quarter (`PASS_UNIT`). Reading twice what is seen costs alike in a small scene and a large one.
A group's opening is trained by what it opens: of its triangles not read before its round, what reading those worth
reading pays, less the passes its members' rows then take; the rest of the decisions as the reading model's
(`reader.py`, okuyan-model.md "6.").
"""

import math

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

import reader as R
import visibility as V

# The passes the work counts a pass share in: a row's pass is a quarter of reading its triangle.
PASS_UNIT = 4.0
# The rounds a query may take at most (the rounds' learned vectors).
ROUNDS = 16
# The tops and member counts of training's deep note (okuyan-model-olcek.md "3.5"): a scene's top drawn from these, its
# groups full half the time and else of 2 to the most members each.
DEEP_TOPS = (4, 8, 16, 32, 64)
DEEP_FULL = 0.5


class LogNumbers(nn.Module):
    """Raw numbers as the network takes them: each number scaled, its signed logarithm (a distance a few powers of ten
    from another is a difference there, so the division of a projection is one), and its sines and cosines at
    frequencies that start as a geometric run and are learned."""

    def __init__(self, count, waves, lowest, highest, scale=1.0):
        super().__init__()
        run = lowest * (highest / lowest) ** (torch.arange(waves, dtype=torch.float64) / max(waves - 1, 1))
        self.frequency = nn.Parameter(run.float().repeat(count, 1))
        self.scale = scale
        self.size = count * (2 + 2 * waves)

    def forward(self, x):
        a = x.unsqueeze(-1) * self.frequency
        return torch.cat([x * self.scale, torch.sign(x) * torch.log1p(x.abs()), torch.sin(a).flatten(-2), torch.cos(a).flatten(-2)], -1)


def cut(n, most, rng=None, full=True):
    """Where runs that cut n items start, and the end: `most` items each, the last what is left; with `rng` and not
    `full`, 2 to `most` each."""
    if full or rng is None:
        ends = np.minimum(np.arange(1, -(-n // most) + 1, dtype=np.int64) * most, n)
    else:
        sizes = rng.integers(2, most + 1, size=n // 2 + 1)
        total = np.cumsum(sizes)
        ends = np.minimum(total[:int(np.searchsorted(total, n)) + 1], n)
    return np.concatenate([np.zeros(1, dtype=np.int64), ends])


def table_of(T, leaf, members, top, rng=None, full=True):
    """A scene's groups over its reading array of T triangles, the leaf level first and each level's in order: by group
    its level, the run of the reading array it covers (`lo`, `hi`), its members (`first`, `count`: triangles of the
    reading array for a leaf group, groups of the level below for the others) and the group it is a member of
    (`parent`, -1 at the top)."""
    b = cut(T, leaf, rng, full)
    levels = [{'lo': b[:-1], 'hi': b[1:], 'first': b[:-1], 'count': b[1:] - b[:-1]}]
    while len(levels[-1]['lo']) > top:
        below = levels[-1]
        b = cut(len(below['lo']), members, rng, full)
        levels.append({'lo': below['lo'][b[:-1]], 'hi': below['hi'][b[1:] - 1], 'first': b[:-1], 'count': b[1:] - b[:-1]})
    offsets = np.cumsum([0] + [len(lv['lo']) for lv in levels])
    out = {key: np.concatenate([lv[key] for lv in levels]) for key in ('lo', 'hi', 'count')}
    out['level'] = np.concatenate([np.full(len(lv['lo']), k, dtype=np.int64) for k, lv in enumerate(levels)])
    out['first'] = np.concatenate([levels[0]['first']] + [lv['first'] + offsets[k - 1] for k, lv in enumerate(levels) if k])
    parent = np.full(offsets[-1], -1, dtype=np.int64)
    for k in range(1, len(levels)):
        parent[offsets[k - 1]:offsets[k]] = offsets[k] + np.repeat(np.arange(len(levels[k]['lo'])), levels[k]['count'])
    out['parent'] = parent
    out['levels'] = len(levels)
    return out


class Table:
    """The groups of some scenes of a cell on the device, padded to the most groups (level -1 past a scene's): what
    `table_of` gives, each group's box (`box`: least corner, greatest), centre and unit, whether it is at the top, each
    reading place's leaf group and slot in it (`leaf_of`, `slot_of`), and each level's groups by scene (`at_level`, -1
    past a scene's). A box is the least and greatest of its triangles' corners, a negative zero read as zero: the core's
    for the standard groups."""

    def __init__(self, cell, scenes, leaf, members, top=256, rng=None):
        dev = cell.rtri.device
        self.scenes = scenes
        host = scenes.cpu().numpy()
        tables = []
        for s in host:
            T = int(cell.triangles_host[s])
            if rng is None:
                tables.append(table_of(T, leaf, members, top))
            else:
                tables.append(table_of(T, leaf, members, int(rng.choice(DEEP_TOPS)), rng, bool(rng.random() < DEEP_FULL)))
        S, G = len(tables), max(len(t['lo']) for t in tables)
        self.G = G

        def padded(key, fill):
            a = np.full((S, G), fill, dtype=np.int64)
            for k, t in enumerate(tables):
                a[k, :len(t[key])] = t[key]
            return torch.tensor(a, device=dev)
        self.level, self.lo, self.hi = padded('level', -1), padded('lo', 0), padded('hi', 0)
        self.first, self.count, self.parent = padded('first', 0), padded('count', 0), padded('parent', -1)
        self.levels = torch.tensor([t['levels'] for t in tables], device=dev)
        self.top = (self.level == self.levels[:, None] - 1) & (self.level >= 0)
        L = int(self.levels.max())
        self.at_level = []
        for k in range(L):
            n = [int((t['level'] == k).sum()) for t in tables]
            a = np.full((S, max(max(n), 1)), -1, dtype=np.int64)
            for j, t in enumerate(tables):
                a[j, :n[j]] = np.nonzero(t['level'] == k)[0]
            self.at_level.append(torch.tensor(a, device=dev))
        Tm = cell.rtri.shape[1]
        leaf_of = np.zeros((S, Tm), dtype=np.int64)
        slot_of = np.zeros((S, Tm), dtype=np.int64)
        for j, t in enumerate(tables):
            leaves = t['level'] == 0
            lo, n = t['lo'][leaves], t['count'][leaves]
            own = np.repeat(np.arange(len(lo)), n)
            leaf_of[j, :len(own)] = own
            slot_of[j, :len(own)] = np.arange(len(own)) - np.repeat(lo, n)
        self.leaf_of, self.slot_of = torch.tensor(leaf_of, device=dev), torch.tensor(slot_of, device=dev)
        # The boxes, from the bottom up: each reading place's triangle, then its leaf group, then each level's members.
        corners = cell.rtri[scenes].view(S, Tm, 3, 3) + 0.0
        inside = torch.arange(Tm, device=dev)[None] < cell.triangles[scenes][:, None]
        lo_t = torch.where(inside[..., None], corners.amin(2), torch.full_like(corners[:, :, 0], math.inf))
        hi_t = torch.where(inside[..., None], corners.amax(2), torch.full_like(corners[:, :, 0], -math.inf))
        least = torch.full((S, G + 1, 3), math.inf, device=dev)
        most = torch.full((S, G + 1, 3), -math.inf, device=dev)
        sink = torch.where(inside, self.leaf_of, G)[..., None].expand(-1, -1, 3)
        least = least.scatter_reduce(1, sink, lo_t, 'amin')
        most = most.scatter_reduce(1, sink, hi_t, 'amax')
        for k in range(1, L):
            to = torch.where(self.level == k - 1, self.parent, G)
            to = torch.where(to < 0, G, to)[..., None].expand(-1, -1, 3)
            least = least.scatter_reduce(1, to, least[:, :G], 'amin')
            most = most.scatter_reduce(1, to, most[:, :G], 'amax')
        self.box = torch.cat([least[:, :G], most[:, :G]], -1)
        real = (self.level >= 0)[..., None]
        self.box = torch.where(real, self.box, torch.zeros_like(self.box))
        self.centre = (self.box[..., :3] + self.box[..., 3:]) * 0.5
        side = (self.box[..., 3:] - self.box[..., :3]).amax(-1)
        unit = cell.scene_unit[scenes][:, None].expand_as(side)
        self.unit = torch.where(side > 0, side, unit)

    def which(self, scene):
        """The rows of the table of views of these scenes."""
        return (scene[:, None] == self.scenes[None]).long().argmax(1)


def frame_of(camera):
    """A view's turn into its frame: the rows are the camera's right, up and forward axes in the scene's axes (the
    forward the look made a unit, the right across it and the camera's up, the up across them)."""
    f = F.normalize(camera[:, 3:6], dim=1)
    r = F.normalize(torch.cross(f, camera[:, 6:9], dim=1), dim=1)
    u = torch.cross(r, f, dim=1)
    return torch.stack([r, u, f], 1)


def box_corners(box):
    """The 8 corners of boxes (least corner, greatest): corner k has the greatest of the axes of its bits (x the
    lowest)."""
    k = torch.arange(8, device=box.device)
    bits = torch.stack([(k >> a) & 1 for a in range(3)], 1).bool()
    return torch.where(bits, box[..., None, 3:], box[..., None, :3])


class Levels(nn.Module):
    """The reading model of many levels (the module's head). `config` holds what it was built with."""

    levels = True

    def __init__(self, width=128, heads=4, layers=2, ff=256, leaf=16, members=16, piece=32, extra=2, near=(2, 8), attention='summary', summaries=64, camera=True,
                 deep=True, stops=True):
        super().__init__()
        self.config = {'levels': True, 'width': width, 'heads': heads, 'layers': layers, 'ff': ff, 'leaf': leaf, 'members': members, 'piece': piece, 'extra': extra,
                       'near': list(near), 'attention': attention, 'summaries': summaries, 'camera': camera, 'deep': deep, 'stops': stops}
        d = width
        self.width, self.heads, self.layers, self.ff, self.leaf, self.members, self.piece, self.extra = d, heads, layers, ff, leaf, members, piece, extra
        self.near, self.attention, self.summaries, self.camera_key, self.deep = list(near), attention, summaries, camera, deep
        # Whether the view decides to stop (T3.4t2): without it a view ends when it opens nothing and reads nothing new,
        # or its rounds run out (`--no-stop`; okuyan-model-olcek.md "3.4").
        self.stops = stops
        self.see_layers, self.fine = 0, 0
        # The query's numbers: the camera's angle, aspect and axes; a group's box corners in the query's frame and the
        # eye in its own; a read triangle's corners in the query's frame and its marks.
        self.camera_numbers = LogNumbers(11, 6, math.pi / 4, math.pi * 4)
        self.box_numbers = LogNumbers(24, 6, math.pi / 64, math.pi * 2)
        self.eye_numbers = LogNumbers(3, 6, math.pi / 8, math.pi * 4)
        self.corner_numbers = LogNumbers(9, 6, math.pi / 64, math.pi * 2)
        self.camera = nn.Sequential(nn.Linear(self.camera_numbers.size, d), nn.ReLU(), nn.Linear(d, d))
        self.group_geo = nn.Sequential(nn.Linear(self.box_numbers.size + self.eye_numbers.size, d), nn.ReLU(), nn.Linear(d, d))
        self.record = nn.Sequential(nn.Linear(self.corner_numbers.size + 2, d), nn.ReLU(), nn.Linear(d, d))
        # The writer: a leaf group's triangles relative to its box; a group's members' short vectors and boxes
        # relative to its own, one writer for every level above the leaves.
        self.leaf_corners = LogNumbers(9, 6, math.pi / 2, math.pi * 16)
        self.leaf_record = nn.Sequential(nn.Linear(self.leaf_corners.size + 2, d), nn.ReLU(), nn.Linear(d, piece))
        self.leaf_writer = nn.Sequential(nn.Linear(leaf * (piece + 1), 2 * d), nn.ReLU(), nn.Linear(2 * d, d))
        self.member_box = LogNumbers(6, 6, math.pi / 2, math.pi * 16)
        self.member_piece = nn.Linear(d, piece)
        self.upper_writer = nn.Sequential(nn.Linear(members * (piece + self.member_box.size + 1), 2 * d), nn.ReLU(), nn.Linear(2 * d, d))
        self.leaf_kind = nn.Parameter(torch.zeros(d))
        self.upper_kind = nn.Parameter(torch.zeros(d))
        self.round = nn.Parameter(torch.zeros(ROUNDS, d))
        self.trunk = R.stack(attention, d, heads, ff, layers, summaries, camera)
        self.ask = R.head(d, leaf)
        self.open = R.head(d, 1)
        self.follow = R.head(d, 3 + 2 * len(near))
        self.stop = R.head(d, 1)
        self.value = R.head(d, 1)
        self.score = R.head(d, 1)
        with torch.no_grad():
            self.ask[-1].bias.fill_(-1.0)
            self.open[-1].bias.fill_(0.0)
            self.follow[-1].bias.copy_(torch.tensor([2.0, 0.0] + [-1.0] * (2 * len(near)) + [-3.0]))
            self.stop[-1].bias.fill_(-2.0)
        # Training's deep note draws its groups by this (`--deep`); set by the tool, none in a measurement.
        self.shapes = None

    def pass_flops(self, n, layers=None):
        total, pairs = R.layer_flops(self.attention, n, self.width, self.heads, self.ff, self.summaries, self.camera_key)
        k = self.layers if layers is None else layers
        return k * total, k * pairs

    def row_pairs(self, rows):
        return rows * rows if self.attention == 'full' else rows * 1024

    def rows_most(self, cell, cap, lately=None):
        """The rows a view of the cell may take in a pass: at first the camera, a quarter of the triangles as group
        rows and the faces up to the cap; once the cell's views have been seen, a margin over the most they had."""
        rows = 1 + cell.triangles_most // 4 + min(cell.faces_most, cap)
        if lately is not None and len(lately) >= 4:
            rows = min(rows, int(1.3 * max(lately)) + 64)
        return rows

    def table(self, cell, scenes):
        """The scenes' groups: the standard ones, or in training with the deep note drawn (`shapes`)."""
        deep = self.shapes if (self.training and self.deep) else None
        return Table(cell, scenes, self.leaf, self.members, rng=deep)

    def write(self, cell, table):
        """The notes of a table's scenes (K117), from the bottom up: a vector a group; written from the scene alone."""
        S, G = table.level.shape
        d, P, dev = self.width, self.piece, table.level.device
        note = torch.zeros(S, G + 1, d, device=dev)
        rows = table.scenes[:, None, None]
        # The leaf groups: their triangles relative to their boxes.
        at = table.at_level[0]
        g = at.clamp_min(0)
        slots = torch.arange(self.leaf, device=dev)
        p = table.lo.gather(1, g)[..., None] + slots
        there = (slots < table.count.gather(1, g)[..., None]) & (at[..., None] >= 0)
        p = torch.where(there, p, 0)
        corners = cell.rtri[rows.expand_as(p), p].view(*p.shape, 3, 3)
        centre = table.centre.gather(1, g[..., None].expand(-1, -1, 3))[:, :, None, None]
        unit = table.unit.gather(1, g)[:, :, None, None, None]
        rel = ((corners - centre) / unit).flatten(-2)
        marks = cell.rflags[rows.expand_as(p), p]
        v = self.leaf_record(torch.cat([self.leaf_corners(rel), marks], -1)) * there[..., None]
        v = torch.cat([v, there[..., None].float()], -1).flatten(-2)
        vec = self.leaf_writer(v) + self.leaf_kind
        note = note.scatter(1, torch.where(at >= 0, at, G)[..., None].expand(-1, -1, d), vec)
        # The levels above: their members' short vectors and boxes relative to their own.
        box = F.pad(table.box, (0, 0, 0, 1))
        for k in range(1, len(table.at_level)):
            at = table.at_level[k]
            g = at.clamp_min(0)
            slots = torch.arange(self.members, device=dev)
            c = table.first.gather(1, g)[..., None] + slots
            there = (slots < table.count.gather(1, g)[..., None]) & (at[..., None] >= 0)
            c = torch.where(there, c, G)
            n = c.shape[1]
            members = note.gather(1, c.view(S, -1, 1).expand(-1, -1, d)).view(S, n, self.members, d)
            mbox = box.gather(1, c.view(S, -1, 1).expand(-1, -1, 6)).view(S, n, self.members, 6)
            centre = table.centre.gather(1, g[..., None].expand(-1, -1, 3)).repeat(1, 1, 2)[:, :, None]
            unit = table.unit.gather(1, g)[:, :, None, None]
            rel = torch.where(there[..., None], (mbox - centre) / unit, torch.zeros_like(mbox))
            v = torch.cat([self.member_piece(members), self.member_box(rel)], -1) * there[..., None]
            v = torch.cat([v, there[..., None].float()], -1).flatten(-2)
            vec = self.upper_writer(v) + self.upper_kind
            note = note.scatter(1, torch.where(at >= 0, at, G)[..., None].expand(-1, -1, d), vec)
        return note[:, :G]

    def encode(self, cell, scene, p, frame, eye, unit):
        """The records of reading places `p` of scenes `scene`: their corners in the query's frame and their marks."""
        corners = cell.rtri[scene, p].view(-1, 3, 3)
        q = torch.einsum('nij,nkj->nki', frame, corners - eye[:, None]) / unit[:, None, None]
        return self.record(torch.cat([self.corner_numbers(q.flatten(1)), cell.rflags[scene, p]], 1))

    def episode(self, cell, views, cap, draw=None, explore=0.0, notes=None):
        """The queries of `views`, together (the module's head). `cap`: the triangles a view reads at most. `draw`: a
        key a view, by which its decisions are drawn (`R.uniform`); without it each decision is the likeliest.
        `explore`: the share of the views that go on past a decision to stop (training alone). `notes`: the views'
        scenes' table and notes, if they are written already."""
        dev = views.device
        B, d = len(views), self.width
        scene = cell.view_scene[views]
        if notes is None:
            own = torch.unique(scene)
            table = self.table(cell, own)
            notes = (table, self.write(cell, table))
        table, written = notes
        which = table.which(scene)
        G = table.G
        T = cell.triangles[scene]
        Tm = int(T.max())
        Fm, Om = cell.faces_most, cell.objects_most
        at = torch.arange(Tm, device=dev)
        inside = at[None] < T[:, None]
        tri_face, tri_object = cell.rtri_face[scene][:, :Tm], cell.rtri_object[scene][:, :Tm]
        face_object, face_first, face_size = cell.face_object[scene], cell.rface_first[scene], cell.face_size[scene]
        budget = T.clamp_max(cap)
        steps = min(int(table.levels[which].max()) + self.extra, ROUNDS - 1)
        level, lo, hi = table.level[which], table.lo[which], table.hi[which]
        parent = table.parent[which]
        leaf_of, slot_of = table.leaf_of[which][:, :Tm], table.slot_of[which][:, :Tm]
        camera = cell.camera[views]
        eye, frame, unit = camera[:, :3], frame_of(camera), cell.scene_unit[scene]
        x = self.camera(self.camera_numbers(torch.cat([camera[:, 9:11], frame.flatten(1)], 1)))[:, None]
        # A group's row: its note and its box seen from the eye.
        box = table.box[which]
        q = torch.einsum('bij,bgkj->bgki', frame, box_corners(box) - eye[:, None, None]) / unit[:, None, None, None]
        eye_g = (eye[:, None] - table.centre[which]) / table.unit[which][..., None]
        gs = written[which] + self.group_geo(torch.cat([self.box_numbers(q.flatten(2)), self.eye_numbers(eye_g)], -1))
        on = table.top[which].clone()
        row_round = torch.where(on, 0, -1)
        opened = torch.zeros(B, G, dtype=torch.bool, device=dev)
        state = x.new_zeros(B, Fm + 1, d)
        held = torch.zeros(B, Fm + 1, device=dev)
        read = torch.zeros(B, Tm, dtype=torch.bool, device=dev)
        born = torch.zeros(B, Tm, dtype=torch.long, device=dev)
        alive = torch.ones(B, dtype=torch.bool, device=dev)
        last = torch.zeros(B, dtype=torch.long, device=dev)
        first = torch.zeros(B, 1, dtype=torch.long, device=dev)
        open_key = None if draw is None else R.mix(draw + 0x68E31DA4)
        rounds = []
        most = 0
        peak = torch.zeros(B, dtype=torch.long, device=dev)
        for r in range(steps + 1):
            m = on.sum(1)
            M = int(m.max())
            gorder = on.to(torch.uint8).argsort(dim=1, descending=True, stable=True)[:, :M]
            gvalid = torch.arange(M, device=dev)[None] < m[:, None]
            gindex = gorder[..., None].expand(-1, -1, d)
            gbefore = gs.gather(1, gindex)
            has = held[:, :Fm] > 0
            n = has.sum(1)
            N = int(n.max())
            seq = torch.cat([x + self.round[r], gbefore], 1)
            pad = torch.cat([first > 0, ~gvalid], 1)
            if N:
                order = has.to(torch.uint8).argsort(dim=1, descending=True, stable=True)[:, :N]
                valid = torch.arange(N, device=dev)[None] < n[:, None]
                index = order[..., None].expand(-1, -1, d)
                before = state.gather(1, index)
                seq = torch.cat([seq, before], 1)
                pad = torch.cat([pad, ~valid], 1)
            most = max(most, 1 + M + N)
            peak = torch.where(alive, torch.maximum(peak, 1 + m + n), peak)
            out = self.trunk(seq, src_key_padding_mask=pad if bool(pad.any()) else None)
            x = torch.where(alive[:, None, None], out[:, :1], x)
            gs = gs.scatter(1, gindex, torch.where((alive[:, None] & gvalid)[..., None], out[:, 1:1 + M], gbefore))
            if N:
                tokens = torch.where((alive[:, None] & valid)[..., None], out[:, 1 + M:], before)
                state = state.scatter(1, index, tokens * valid[..., None])
            last = torch.where(alive, torch.full_like(last, r), last)
            if r == steps:
                break
            step = {'round': r}
            began = read.any(1)
            if r >= 1 and self.stops:
                # Once something was read the view decides whether it is done.
                logit = self.stop(x[:, 0]).squeeze(-1)
                stop = logit > 0 if draw is None else R.uniform(draw, r, 2, first).squeeze(1) < torch.sigmoid(logit.detach())
                if explore and draw is not None:
                    stop = stop & (R.uniform(draw, r, 3, first).squeeze(1) >= explore)
                deciding = alive & began
                stop = stop & deciding
                with torch.no_grad():
                    now = x.new_full((B, Fm + 1), -math.inf)
                    if N:
                        now = now.scatter(1, torch.where(valid, order, Fm), self.score(tokens).squeeze(-1))
                step.update(value=self.value(x[:, 0]).squeeze(-1), stop_logit=logit, stop_entropy=R.entropy_of_logit(logit), deciding=deciding, went=deciding & ~stop,
                            now_logit=now[:, :Fm])
                alive = alive & ~stop
            # The groups above the leaves that are rows and not open decide whether they open.
            olog = self.open(gs).squeeze(-1)
            can_open = on & ~opened & (level >= 1) & alive[:, None]
            ochance = torch.sigmoid(olog.detach())
            gat = torch.arange(G, device=dev)[None].expand(B, -1)
            new_open = (olog > 0 if draw is None else R.uniform(open_key, r, 0, gat) < ochance) & can_open
            opened = opened | new_open
            joins = (parent >= 0) & new_open.gather(1, parent.clamp_min(0))
            on = on | joins
            row_round = torch.where(joins, r + 1, row_round)
            step.update(open_logit=olog, can_open=can_open, new_open=new_open)
            step['open_entropy'] = (R.entropy_of_logit(olog) * can_open).sum() / can_open.sum().clamp_min(1)
            # The leaf groups that are rows ask for their triangles not read yet.
            logit = self.ask(gs).reshape(B, G * self.leaf).gather(1, leaf_of * self.leaf + slot_of)
            askable = on.gather(1, leaf_of) & (level.gather(1, leaf_of) == 0)
            unread = inside & ~read & alive[:, None] & askable
            chance = torch.sigmoid(logit.detach())
            want = logit > 0 if draw is None else R.uniform(draw, r, 0, at[None].expand(B, -1)) < chance
            asked = want & unread
            step.update(ask_logit=logit, unread=unread, asked=asked)
            step['ask_entropy'] = (R.entropy_of_logit(logit) * unread).sum() / unread.sum().clamp_min(1)
            obj_mask = torch.zeros(B, Tm, dtype=torch.bool, device=dev)
            lo_r = hi_r = torch.zeros(B, 0, dtype=torch.long, device=dev)
            if N:
                follow_logp = F.log_softmax(self.follow(tokens), -1)
                able = valid & alive[:, None]
                c = R.pick(follow_logp, None if draw is None else R.uniform(draw, r, 1, order)) * able
                start = face_first.gather(1, order)
                end = start + face_size.gather(1, order)
                K = len(self.near)
                lo_r, hi_r = torch.where(c == 1, start, 0), torch.where(c == 1, end, 0)
                for j, k in enumerate(self.near):
                    lo_r, hi_r = torch.where(c == 2 + j, end, lo_r), torch.where(c == 2 + j, end + k, hi_r)
                    lo_r, hi_r = torch.where(c == 2 + K + j, start - k, lo_r), torch.where(c == 2 + K + j, start, hi_r)
                hi_r = torch.minimum(hi_r.clamp_min(0), T[:, None])
                lo_r = torch.minimum(lo_r.clamp_min(0), hi_r)
                whole, to = c == 2 + 2 * K, face_object.gather(1, order)
                obj_asked = torch.zeros(B, Om + 1, dtype=torch.bool, device=dev).scatter_(1, torch.where(whole, to, Om), True)
                obj_asked[:, Om] = False
                obj_mask = obj_asked.gather(1, tri_object)
                step.update(follow_logp=follow_logp.gather(-1, c[..., None]).squeeze(-1) * able, whole=whole, to=to)
                step['follow_entropy'] = (R.entropy_of(follow_logp) * able).sum() / able.sum().clamp_min(1)
            # What is asked for and not yet read is read, up to the cap; past it the model's own order: what the read
            # faces ask for first, then the leaf groups' requests from the likeliest down; equal ones in the array's order.
            one = torch.ones_like(lo_r)
            runs = torch.zeros(B, Tm + 1, dtype=torch.long, device=dev).scatter_add_(1, lo_r, one).scatter_add_(1, hi_r, -one).cumsum(1)[:, :Tm]
            new = ((runs > 0) | obj_mask | asked) & ~read & inside & alive[:, None]
            first_of = torch.where(new, torch.where((runs > 0) | obj_mask, torch.full_like(chance, 2.0), chance), torch.full_like(chance, -1.0))
            place = torch.empty_like(born).scatter_(1, first_of.argsort(dim=1, descending=True, stable=True), at[None].expand(B, -1))
            new = new & (place < (budget - read.sum(1)).clamp_min(0)[:, None])
            step.update(lo=lo_r, hi=hi_r, new=new, obj_new=obj_mask & new, cover=(runs + obj_mask.long() + asked.long()).clamp_min(1))
            rounds.append(step)
            # A view that opens nothing and reads nothing new is done.
            alive = alive & (new.any(1) | new_open.any(1))
            if not bool(alive.any()):
                break
            b, t = new.nonzero(as_tuple=True)
            f = tri_face[b, t]
            state = state.index_put((b, f), self.encode(cell, scene[b], t, frame[b], eye[b], unit[b]), accumulate=True)
            held = held.index_put((b, f), torch.ones(len(b), device=dev), accumulate=True)
            read = read | new
            born = torch.where(new, torch.full_like(born, r + 1), born)
        has = held[:, :Fm] > 0
        n = has.sum(1)
        N = int(n.max())
        face_logit = x.new_full((B, Fm + 1), -math.inf)
        if N:
            order = has.to(torch.uint8).argsort(dim=1, descending=True, stable=True)[:, :N]
            valid = torch.arange(N, device=dev)[None] < n[:, None]
            logit = self.score(state.gather(1, order[..., None].expand(-1, -1, d))).squeeze(-1)
            face_logit = face_logit.scatter(1, torch.where(valid, order, Fm), logit)
        return {'face_logit': face_logit[:, :Fm], 'read': read, 'born': born, 'last': last, 'rounds': rounds, 'triangles': T, 'scene': scene, 'tri_face': tri_face,
                'tri_object': tri_object, 'most': most, 'rows': peak, 'row_round': row_round, 'opened': opened, 'lo': lo, 'hi': hi, 'count': table.count[which], 'level': level,
                'steps': steps}

    def view_scores(self, cell, views, ep, args, work=None):
        """A batch's losses and each view's numbers, as `reader.view_scores`; the work over the view's visible
        triangles (the module's head), the accuracy visible-weighted, and the openings trained by what they open."""
        B = len(views)
        work = args.work if work is None else work
        Fm, Om = cell.faces_most, cell.objects_most
        y, area = cell.seen_d[views], cell.area_d[views]
        read_face = ep['face_logit'] > -math.inf
        weight = V.loss_weights(y.float(), area, None, 1.0) * (torch.arange(Fm, device=y.device)[None] < cell.faces[ep['scene']][:, None])
        bce = F.binary_cross_entropy_with_logits(torch.where(read_face, ep['face_logit'], torch.zeros_like(ep['face_logit'])), y.float(), reduction='none')
        known = weight * read_face
        supervised = (bce * known).sum() / known.sum().clamp_min(1.0)
        read, T, tri_face, tri_object = ep['read'], ep['triangles'], ep['tri_face'], ep['tri_object']
        face_size = cell.face_size[ep['scene']]
        with torch.no_grad():
            miss = -math.log(args.miss)
            loss = bce.detach()
            scale = weight.sum(1)
            visible = (face_size * y).sum(1).float()
            seen = visible.clamp_min(args.work_floor)
            div = torch.where(y, (weight * y).sum(1, keepdim=True).clamp_min(1.0), scale[:, None])
            gain = torch.where(y, weight * (miss - loss.clamp_max(miss)), -loss) * read_face / div
            per_face = torch.zeros(B, Fm + 1, device=read.device).scatter_add(1, tri_face, read.float())
            gain = F.pad(gain / per_face[:, :Fm].clamp_min(1.0), (0, 1))
            passes = (ep['last'][:, None] - ep['born'] + 1).clamp_min(0) * read
            worth = (gain.gather(1, tri_face) - work * (1.0 + args.compute * passes / PASS_UNIT) / seen[:, None]) * read
            rr = ep['row_round']

            def row_passes(end):
                """The passes of the group rows up to pass `end`, by view."""
                return ((end[:, None] - rr + 1).clamp_min(0) * (rr >= 0)).sum(1).float()
            read_share = read.sum(1) / seen
            pass_share = passes.sum(1) / (PASS_UNIT * seen)
            note_share = row_passes(ep['last']) / (PASS_UNIT * seen)
            total = area.sum(1)
            found = torch.where(total > 0, (area * (y & read_face)).sum(1) / total.clamp_min(1e-30), torch.ones_like(total))
            view_loss = (torch.where(y, weight * torch.where(read_face, loss.clamp_max(miss), torch.full_like(loss, miss)), loss * read_face) / div).sum(1)
            score = -view_loss - work * (read_share + args.compute * (pass_share + note_share))

            def finished_at(r, logit):
                got = logit > -math.inf
                then = F.binary_cross_entropy_with_logits(torch.where(got, logit, torch.zeros_like(logit)), y.float(), reduction='none')
                lost = (torch.where(y, weight * torch.where(got, then.clamp_max(miss), torch.full_like(then, miss)), then * got) / div).sum(1)
                had = read & (ep['born'] <= r)
                through = ((r - ep['born'] + 1).clamp_min(0) * had).sum(1) / (PASS_UNIT * seen)
                notes = row_passes(torch.full_like(ep['last'], r)) / (PASS_UNIT * seen)
                return -lost - work * (had.sum(1) / seen + args.compute * (through + notes))
            size = F.pad(face_size.float().clamp_min(1.0), (0, 1), value=1.0)
            would = (F.pad(torch.where(y, weight * (miss - loss.clamp_max(miss) * read_face), torch.zeros_like(loss)) / div, (0, 1)) / size).gather(1, tri_face)
            heft = (scale / T)[:, None]
        policy = supervised.new_zeros(())
        value = supervised.new_zeros(())
        entropy = supervised.new_zeros(())
        credited = torch.zeros(B, device=read.device)
        opened = torch.zeros(B, device=read.device)
        for step in ep['rounds']:
            share = worth / step['cover'] * step['new']
            mine = share * step['asked']
            credited = credited + mine.sum(1)
            with torch.no_grad():
                cost = work * (1.0 + args.compute * (ep['last'][:, None] - step['round']).clamp_min(0) / PASS_UNIT) / seen[:, None]
                pay = torch.where(step['asked'] & step['new'], worth, would - cost)
                heavy = pay.abs() * heft * step['unread']
            step['pay'] = pay
            policy = policy + args.ask * (heavy * F.binary_cross_entropy_with_logits(step['ask_logit'], (pay > 0).float(), reduction='none')).sum()
            entropy = entropy + step['ask_entropy']
            # A group's opening: of its triangles not read before the round, what reading those worth reading pays, less
            # the passes of its members' rows from the next pass on.
            with torch.no_grad():
                r0 = step['round']
                fresh = ~((ep['born'] > 0) & (ep['born'] <= r0)) & (torch.arange(read.shape[1], device=read.device)[None] < T[:, None])
                prefix = F.pad((pay.clamp_min(0) * fresh).double().cumsum(1), (1, 0))
                worth_it = (prefix.gather(1, ep['hi']) - prefix.gather(1, ep['lo'])).float()
                gain = worth_it - work * args.compute * ep['count'] * (ep['last'][:, None] - r0).clamp_min(0) / (PASS_UNIT * seen[:, None])
            step['open_gain'] = gain
            policy = policy + args.ask * (gain.abs() * heft * step['can_open'] * F.binary_cross_entropy_with_logits(step['open_logit'], (gain > 0).float(), reduction='none')).sum()
            entropy = entropy + step['open_entropy']
            opened = opened + step['new_open'].sum(1)
            if 'follow_logp' in step:
                prefix = F.pad(share.double().cumsum(1), (1, 0))
                credit = (prefix.gather(1, step['hi']) - prefix.gather(1, step['lo'])).float()
                whole, to = step['whole'], step['to']
                by_object = torch.zeros(B, Om + 1, device=read.device).scatter_add(1, tri_object, share * step['obj_new'])
                askers = torch.zeros(B, Om + 1, device=read.device).scatter_add(1, torch.where(whole, to, Om), torch.ones_like(share[:, :1]).expand_as(to))
                own = (by_object / askers.clamp_min(1.0)).gather(1, to) * whole
                credited = credited + credit.sum(1) + own.sum(1)
                policy = policy - ((credit + own) * step['follow_logp']).sum()
                entropy = entropy + step['follow_entropy']
            if 'stop_logit' in step:
                deciding = step['deciding']
                with torch.no_grad():
                    step['now_score'] = finished_at(step['round'], step['now_logit'])
                    step['gain'] = (score - step['now_score']) * step['went']
                policy = policy + args.stop * (step['gain'].abs() * F.binary_cross_entropy_with_logits(step['stop_logit'], (step['gain'] < 0).float(), reduction='none')).sum()
                value = value + ((step['value'] - score) ** 2 * deciding).sum()
                entropy = entropy + (step['stop_entropy'] * deciding).sum() / deciding.sum().clamp_min(1)
        numbers = {'score': score, 'found': found, 'read': read.sum(1) / T, 'ratio': read.sum(1) / visible.clamp_min(1.0), 'passes': pass_share, 'note': note_share,
                   'rounds': ep['last'].float(), 'rows': ep['rows'].float(), 'opened': opened, 'worth': worth.sum(1), 'credited': credited}
        return supervised, policy / B, value / B, entropy / max(len(ep['rounds']), 1), numbers


# The window starts at this threshold when the model has no tier (as `reader.py`'s).
WINDOW_THRESHOLD = 0.01
# The LogNumbers of the model (their scales go to the build; the rest is in the weights).
NUMBERS = ('camera_numbers', 'box_numbers', 'eye_numbers', 'corner_numbers', 'leaf_corners', 'member_box')


@torch.no_grad()
def export(model, args, device):
    """--export of the model of many levels (T3.4t3; okuyan-model-cikarim.md): the weights as `reader.py --export`
    writes them, the build (`levels.txt`: its sizes, the cap of its reads in triangles, the threshold the window starts
    at and the scales of its LogNumbers), the tiers and the plan, and the parity: of every `--export-views`-th view of each
    scene of the --test directories in --cells, its groups the standard ones and each decision the likeliest (K121), the
    view (`parity.tsv`: directory, view, cell, scene, last pass), the triangles it read by the scene's numbers with the
    round after which each was read (`parity_born.npy`, pairs), the groups it opened by their index in the standard
    groups (leaf level first; `parity_open.npy`) and the score logit of each face read (`parity_face.npy`,
    `parity_logit.npy`), by view from the offsets (`parity_reads.npy`, `parity_opens.npy`, `parity_faces.npy`)."""
    import json
    import os
    import time
    model.eval()
    out = args.out
    flat, lines, at = [], [], 0
    for name, t in model.state_dict().items():
        a = t.detach().cpu().float().numpy().ravel()
        lines.append(f'{name} {"x".join(str(d) for d in t.shape)} {at}')
        flat.append(a)
        at += len(a)
    np.save(os.path.join(out, 'weights.npy'), np.concatenate(flat).astype('<f4'))
    with open(os.path.join(out, 'weights.txt'), 'w', encoding='utf-8', newline='\n') as f:
        f.write('\n'.join(lines) + '\n')
    c = model.config
    build = ['kind levels', f'stops {int(model.stops)}', f'width {c["width"]}', f'heads {c["heads"]}', f'layers {c["layers"]}', f'ff {c["ff"]}', f'leaf {c["leaf"]}', f'members {c["members"]}',
             f'piece {c["piece"]}', f'extra {c["extra"]}', f'near {",".join(str(k) for k in c["near"])}', f'attention {c["attention"]}', f'summaries {c["summaries"]}',
             f'camera {int(c["camera"])}', f'cap {args.cap_rows}', f'threshold {WINDOW_THRESHOLD!r}', f'rounds {ROUNDS}']
    build += [f'scale {name} {getattr(model, name).scale!r}' for name in NUMBERS]
    with open(os.path.join(out, 'levels.txt'), 'w', encoding='utf-8', newline='\n') as f:
        f.write('\n'.join(build) + '\n')
    report = os.path.join(os.path.dirname(args.load), 'report.json')
    trained = json.load(open(report, encoding='utf-8')) if os.path.isfile(report) else None
    with open(os.path.join(out, 'thresholds.txt'), 'w', encoding='utf-8', newline='\n') as f:
        if trained:
            f.write(''.join(f'{key.replace("/", " ")} {th!r}\n' for key, th in trained['thresholds'].items()))
    if trained:
        ra = trained['args']
        dirs = [('train', d) for d in ra['train'].split(',')]
        if ra.get('hard'):
            dirs += [('train', d) for d in R.read_pool(ra['hard'])]
        dirs += [('fresh', d) for d in ra['fresh'].split(',')] + [('test', d) for d in ra['test'].split(',')]
        cells, plan, seen = set(ra['cells'].split(',')), [], set()
        for split, d in dirs:
            for line in open(os.path.join(d, 'scenes.txt'), encoding='utf-8'):
                words = line.split()
                if words[1].rsplit('-', 1)[0] in cells and words[1] not in seen:
                    seen.add(words[1])
                    plan.append(' '.join([split] + words[1:words.index('objects')]))
        with open(os.path.join(out, 'plan.txt'), 'w', encoding='utf-8', newline='\n') as f:
            f.write('\n'.join(plan) + '\n')
    rows, born, opens, faces, logits = [], [], [], [], []
    reads, opened, counts = [0], [0], [0]
    t0 = time.time()
    for directory in (args.test.split(',') if args.test else []):
        for name, cell in R.cells_of([directory], 'test', args.cells.split(','), device).items():
            for s in range(len(cell.names)):
                views = np.nonzero(cell.scene_host == s)[0][::args.export_views]
                for v in views:
                    ep = model.episode(cell, torch.tensor([v], dtype=torch.long, device=device), args.cap_rows)
                    b = ep['born'][0].cpu().numpy()
                    p = np.nonzero(b)[0]
                    order = cell.read_order[s]
                    born.append(np.stack([order[p], b[p]], 1).astype('<i4'))
                    g = np.nonzero(ep['opened'][0].cpu().numpy())[0]
                    opens.append(g.astype('<i4'))
                    logit = ep['face_logit'][0].cpu().numpy()
                    f = np.nonzero(logit > -np.inf)[0]
                    faces.append(f.astype('<i4'))
                    logits.append(logit[f].astype('<f4'))
                    reads.append(reads[-1] + len(p))
                    opened.append(opened[-1] + len(g))
                    counts.append(counts[-1] + len(f))
                    rows.append((directory, int(cell.source_view[v]), name, cell.names[s], int(ep['last'][0])))
            print(f'parity: {directory} {name}: {sum(r[2] == name and r[0] == directory for r in rows)} views', flush=True)
    with open(os.path.join(out, 'parity.tsv'), 'w', encoding='utf-8', newline='\n') as f:
        f.write('directory\tview\tcell\tscene\tlast\n')
        f.write(''.join('\t'.join(str(x) for x in r) + '\n' for r in rows))
    empty_i, empty_f = np.zeros(0, dtype='<i4'), np.zeros(0, dtype='<f4')
    np.save(os.path.join(out, 'parity_born.npy'), np.concatenate(born) if born else np.zeros((0, 2), dtype='<i4'))
    np.save(os.path.join(out, 'parity_open.npy'), np.concatenate(opens) if opens else empty_i)
    np.save(os.path.join(out, 'parity_face.npy'), np.concatenate(faces) if faces else empty_i)
    np.save(os.path.join(out, 'parity_logit.npy'), np.concatenate(logits) if logits else empty_f)
    np.save(os.path.join(out, 'parity_reads.npy'), np.array(reads, dtype='<i8'))
    np.save(os.path.join(out, 'parity_opens.npy'), np.array(opened, dtype='<i8'))
    np.save(os.path.join(out, 'parity_faces.npy'), np.array(counts, dtype='<i8'))
    print(f'exported {args.load} to {out}: {at} weights, {len(rows)} parity views in {time.time() - t0:.0f} s', flush=True)
