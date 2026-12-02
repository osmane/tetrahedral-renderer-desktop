"""The reading model (T3.4r1; K110, K112-K117; docs/mimari/okuyan-model.md): the model writes its own note of a scene
once, when the scene is loaded; a query takes the camera and that note, reads the part of the scene it chooses, and
gives the faces the view sees.

Nothing is written by hand for it: no filter, no neighbourhood, no features, no derived data of the faces, no search
structure. The scene stays in its own arrays, in its own order: the triangles' corner coordinates, each triangle's
face and each face's object.

The note (K117). The triangle array is cut, in its own order, into runs of `--run` triangles. The writer's layers
take a run's triangles (their raw numbers, as a record's) and give one vector: what it holds is learned, by the
query's training alone. The note takes the scene alone, never a camera: it is written once a scene.

A view's query runs in rounds. Beside the camera's numbers it is given the scene's fixed numbers: the eight corners of
its box and the counts of its triangles, faces and objects.

- a pass of the layers over the camera's vector, the note's vectors and the faces read so far (none at first);
- after the first read the model decides whether it is done;
- each of the note's vectors asks, a triangle of its own run at a time, whether it is read; each face read asks for
  nothing, for the rest of its triangles, for the triangles next to it in the array, after it or before it
  (`--near`), or for the rest of its object (the scene's own indices);
- the triangles asked for and not yet read are read, up to the view's cap (`--cap`, a share of the scene's triangles),
  each with its raw numbers: nine coordinates and three order numbers (triangle, face, object). A record is a face:
  its vector is the sum of its read triangles' numbers through the record's layers.

There are at most `--steps` reads. A face of which something was read gets a score; a face of which nothing was read
is not listed. The scene's raw data never passes whole through a query; the note does, a vector a run.

The score a view is trained by has two terms (K113). Accuracy: the face model's loss (a visible face weighs 2 + 100
times its share of the screen, a hidden one 1) over every face of the scene, where a visible face not read counts as
one scored `--miss`, and a hidden face not read costs nothing. Work: the share of the scene's triangles read, plus
`--compute` times the share of passes through the layers (the read triangles' and the note's vectors'), times
`--work`. The scores of the read faces are trained by the gradient of the first term. The decisions (what to ask, when
to stop) are discrete and are trained by the score. A read face's request is credited with what the triangles it
brought added to the view's score (a visible face found, a hidden face read in vain, the work), shared among the
requests of the round that asked for the same triangle. A note's request, a triangle each, is trained by what reading
that triangle pays against leaving it: what it added if it was read, what it would have added if it was not (a visible
face missed, the work saved); the request's chance goes up where that is positive, down where it is negative
(`view_scores`). The decision to stop is trained the same way, by what going on paid: a view that went on has its
score set against the score it would have had by finishing there (the read faces scored as they stood, the later
reads and passes not done); the chance of going on rises where that is positive and falls where it is negative. In
training a share of the views (`--explore`) goes on whatever was decided, so that the later rounds stay trained and
what they bring stays known; a measurement forces nothing. The writer is trained through the query: by the requests
and by the scores' gradient.

In training a decision is drawn by its chance; a measurement takes each decision the likeliest (K121), and `--drawn`
measures with drawn decisions instead. A drawn decision's random number comes from the view's key, the round, the
decision's kind and its place in the scene (`uniform`), and from nothing else: in measurement the key is made of the
seed and the camera's numbers, so a camera has one answer whatever views are beside it.

The hard views (K119). `--score` answers every view of some directories with a model (`--load`) and writes by view the
visible area it read (`scored.tsv`); with `--pool n` the n views that missed the most of it are the hard pool
(`pool.tsv`). A training given the pool (`--hard`) shows of it, each epoch, the share `--hard-share` of the views it
shows, drawn evenly from the pool; the rest of the epoch is `--views` views of each cell of `--train`.

The thresholds are chosen on the fresh scenes by groups (K79, K87), and the test views are scored at them (K73's
tiers). The model is not set beside the earlier face models (K115): its measure is its own tiers, the share of the
scene it reads and its work.

Usage: python -I -X utf8 -u -B tools/train/reader.py <out dir> --train <dir>[,<dir>...] --fresh <dir>[,<dir>...]
       --test <dir> [--cells city100,clutter] [--epochs n] [--seed n] [--work w] [--work-rise n] [--cap share] [--steps n]
       [--run n] [--views n] [--explore share] [--memory share] [--load <model.pt>] [--drawn]
       [--hard <pool.tsv> --hard-share share] [--attention full|summary|linear] [--summaries m] [--camera]
       python -I -X utf8 -u -B tools/train/reader.py <out dir> --load <model.pt> --score <dir>[,<dir>...] [--pool n]

The trunk's attention (T3.4s, `--attention`): every row to every row (`full`, the models up to buyuk-w003-s1); or m
learned summaries a layer that look at the rows and at each other, the rows looking at them and, with `--camera`, at
the camera's row (`summary`); or linear attention (`linear`). The new forms' work grows with the rows, not their square.
"""

import argparse
import collections
import json
import math
import os
import sys
import time
import warnings

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import visibility as V  # noqa: E402

POSES = ('other', 'streets', 'flight', 'far', 'roam', 'random')
# The thresholds at which the report shows the scores apart from the reading (`report_of`).
READ_THRESHOLDS = (0.5, 0.1, 0.01)


def log(*a):
    print(*a, flush=True)


class Cell:
    """The scenes of one cell (a kind and size) of a split, and their views, as padded tensors on the device. A
    scene's arrays keep their own order: the triangles' corners (`tri`), each triangle's face in the scene
    (`tri_face`) and that face's object (`tri_object`); the rows past a scene's triangles point at a sink face and
    object past the last. A face's triangles are a run of the array (`face_first`, `face_size`). A scene's fixed
    numbers are the eight corners of its box (`box`) and its counts of triangles, faces and objects (`counts`). A
    view has its camera, its scene and, over the scene's faces, which it sees and how much of the screen each
    covers; and where it came from: its directory and its index in that directory's views (`source_dir`,
    `source_view`)."""

    def __init__(self, name, split):
        self.name, self.split = name, split
        self.names, self.scenes, self.cameras, self.seen, self.area, self.kind, self.scene_of = [], [], [], [], [], [], []
        self.source_dir, self.source_view = [], []

    def add(self, arrays, s, name, directory, keep=None):
        """Scene `s` of a directory's arrays and its views; with `keep` (the directory's views wanted) those alone."""
        views = np.nonzero((arrays['view_scene'] == s) & (arrays['view_flags'] == 0))[0]
        if keep is not None:
            views = views[np.isin(views, keep)]
            if not len(views):
                return
        sf, ft = arrays['scene_faces'].astype(np.int64), arrays['face_triangles'].astype(np.int64)
        f0, f1 = int(sf[s]), int(sf[s + 1])
        t0, t1 = int(ft[f0]), int(ft[f1])
        face_object = arrays['face_object'][f0:f1].astype(np.int64)
        tri_face = np.repeat(np.arange(f1 - f0, dtype=np.int64), np.diff(ft[f0:f1 + 1]))
        scene = {'tri': arrays['triangles'][t0:t1].reshape(-1, 9).astype(np.float32), 'tri_face': tri_face, 'face_object': face_object}
        if 'read_faces' in arrays:
            # The reading order of the scene (T3.4t1, `tetra-viewer --reading-order`): its faces in that order, each
            # face's triangles in the scene's order; the scene's unit; the core's boxes of its standard groups.
            faces = arrays['read_faces'][f0:f1].astype(np.int64)
            local = ft[f0:f1 + 1] - t0
            sizes = np.diff(local)[faces]
            scene['order'] = np.repeat(local[faces], sizes) + (np.arange(int(sizes.sum())) - np.repeat(np.cumsum(sizes) - sizes, sizes))
            scene['unit'] = float(arrays['read_unit'][s])
            sl = arrays['read_scene_levels'].astype(np.int64)
            lv = arrays['read_levels'].astype(np.int64)
            scene['boxes'] = [arrays['read_boxes'][lv[k]:lv[k + 1]] for k in range(sl[s], sl[s + 1])]
        self.scenes.append(scene)
        self.source_dir += [directory] * len(views)
        self.source_view.append(views.astype(np.int64))
        first = arrays['view_visible'].astype(np.int64)
        seen = np.zeros((len(views), f1 - f0), dtype=bool)
        area = np.zeros((len(views), f1 - f0), dtype=np.float32)
        for k, v in enumerate(views):
            face = arrays['visible_face'][first[v]:first[v + 1]].astype(np.int64) - f0
            seen[k, face] = True
            area[k, face] = arrays['visible_area'][first[v]:first[v + 1]]
        self.cameras.append(arrays['view_camera'][views].astype(np.float32))
        self.kind.append(arrays['view_kind'][views].astype(np.int64) if 'view_kind' in arrays else np.zeros(len(views), dtype=np.int64))
        self.seen.append(seen)
        self.area.append(area)
        self.scene_of.append(np.full(len(views), len(self.names), dtype=np.int64))
        self.names.append(name)

    def finish(self, device):
        S = len(self.scenes)
        self.triangles_most = max(len(s['tri']) for s in self.scenes)
        self.faces_most = max(len(s['face_object']) for s in self.scenes)
        self.objects_most = max(int(s['face_object'].max()) + 1 for s in self.scenes)
        tri = np.zeros((S, self.triangles_most, 9), dtype=np.float32)
        tri_face = np.full((S, self.triangles_most), self.faces_most, dtype=np.int64)
        tri_object = np.full((S, self.triangles_most), self.objects_most, dtype=np.int64)
        face_object = np.zeros((S, self.faces_most), dtype=np.int64)
        face_first = np.zeros((S, self.faces_most), dtype=np.int64)
        face_size = np.zeros((S, self.faces_most), dtype=np.int64)
        box = np.zeros((S, 24), dtype=np.float32)
        counts = np.zeros((S, 3), dtype=np.float32)
        for k, s in enumerate(self.scenes):
            n = len(s['tri'])
            tri[k, :n], tri_face[k, :n], tri_object[k, :n] = s['tri'], s['tri_face'], s['face_object'][s['tri_face']]
            face_object[k, :len(s['face_object'])] = s['face_object']
            sizes = np.bincount(s['tri_face'], minlength=len(s['face_object']))
            face_size[k, :len(sizes)], face_first[k, :len(sizes)] = sizes, np.cumsum(sizes) - sizes
            points = s['tri'].reshape(-1, 3)
            ends = (points.min(0), points.max(0))
            box[k] = np.array([[ends[i][0], ends[j][1], ends[m][2]] for i in (0, 1) for j in (0, 1) for m in (0, 1)], dtype=np.float32).reshape(-1)
            counts[k] = (n, len(s['face_object']), int(s['face_object'].max()) + 1)
        self.box = torch.tensor(box, device=device)
        self.counts = torch.tensor(counts, device=device)
        self.triangles_host = np.array([len(s['tri']) for s in self.scenes], dtype=np.int64)
        if all('order' in s for s in self.scenes):
            # The scenes in their reading order (T3.4t1): by reading place its triangle's corners, face and object, and
            # its marks (of the face, of the object of the place before); where each face's triangles start; the units.
            Tm, Fm = self.triangles_most, self.faces_most
            rtri = np.zeros((S, Tm, 9), dtype=np.float32)
            rtri_face = np.full((S, Tm), Fm, dtype=np.int64)
            rtri_object = np.full((S, Tm), self.objects_most, dtype=np.int64)
            rflags = np.zeros((S, Tm, 2), dtype=np.float32)
            rface_first = np.zeros((S, Fm), dtype=np.int64)
            unit = np.zeros(S, dtype=np.float32)
            for k, s in enumerate(self.scenes):
                n, o = len(s['tri']), s['order']
                rtri[k, :n], rtri_face[k, :n] = s['tri'][o], s['tri_face'][o]
                rtri_object[k, :n] = s['face_object'][rtri_face[k, :n]]
                rflags[k, 1:n, 0] = rtri_face[k, 1:n] == rtri_face[k, :n - 1]
                rflags[k, 1:n, 1] = rtri_object[k, 1:n] == rtri_object[k, :n - 1]
                at = np.full(len(s['face_object']), -1, dtype=np.int64)
                firsts = np.nonzero(np.r_[True, rtri_face[k, 1:n] != rtri_face[k, :n - 1]])[0]
                at[rtri_face[k, firsts]] = firsts
                rface_first[k, :len(at)] = np.maximum(at, 0)
                unit[k] = s['unit']
            self.rtri, self.rtri_face, self.rtri_object = torch.tensor(rtri, device=device), torch.tensor(rtri_face, device=device), torch.tensor(rtri_object, device=device)
            self.rflags, self.rface_first, self.scene_unit = torch.tensor(rflags, device=device), torch.tensor(rface_first, device=device), torch.tensor(unit, device=device)
            self.read_boxes = [s['boxes'] for s in self.scenes]
            self.read_order = [s['order'] for s in self.scenes]
        self.face_object_host = face_object
        self.faces_host = np.array([len(s['face_object']) for s in self.scenes], dtype=np.int64)
        self.tri = torch.tensor(tri, device=device)
        self.tri_face = torch.tensor(tri_face, device=device)
        self.tri_object = torch.tensor(tri_object, device=device)
        self.triangles = torch.tensor([len(s['tri']) for s in self.scenes], dtype=torch.long, device=device)
        self.faces = torch.tensor(self.faces_host, device=device)
        self.face_object = torch.tensor(face_object, device=device)
        self.face_first = torch.tensor(face_first, device=device)
        self.face_size = torch.tensor(face_size, device=device)
        views = sum(len(c) for c in self.cameras)
        seen = np.zeros((views, self.faces_most), dtype=bool)
        area = np.zeros((views, self.faces_most), dtype=np.float32)
        at = 0
        for a, b in zip(self.seen, self.area):
            seen[at:at + len(a), :a.shape[1]], area[at:at + len(a), :a.shape[1]] = a, b
            at += len(a)
        self.seen_host, self.area_host = seen, area
        self.scene_host = np.concatenate(self.scene_of)
        self.kind_host = np.concatenate(self.kind)
        self.source_view = np.concatenate(self.source_view)
        self.camera = torch.tensor(np.concatenate(self.cameras), device=device)
        self.view_scene = torch.tensor(self.scene_host, device=device)
        self.seen_d = torch.tensor(seen, device=device)
        self.area_d = torch.tensor(area, device=device)
        self.views = views
        del self.scenes, self.cameras, self.seen, self.area, self.kind, self.scene_of
        return self


def cells_of(dirs, split, wanted, device, keep=None):
    """The cells of a split from its directories (a session's train or fresh, the fixed test): a scene's cell is its
    name before the seed. `keep`: by directory, the views wanted (the hard pool); a scene without one is left out."""
    cells = {}
    for directory in dirs:
        if keep is not None and directory not in keep:
            continue
        arrays = V.load(directory)
        for s, line in enumerate(open(os.path.join(directory, 'scenes.txt'), encoding='utf-8')):
            name = line.split()[1]
            cell = name.rsplit('-', 1)[0]
            if cell in wanted:
                cells.setdefault(cell, Cell(cell, split)).add(arrays, s, name, directory, None if keep is None else keep[directory])
    return {name: cells[name].finish(device) for name in wanted if name in cells and cells[name].scenes}


class Numbers(nn.Module):
    """Raw numbers as the network takes them: each number, scaled, and its sines and cosines at frequencies that start
    as a geometric run and are learned (a camera's numbers without them did not hold a tier in T3.4q)."""

    def __init__(self, count, waves, lowest, highest, scale=1.0):
        super().__init__()
        run = lowest * (highest / lowest) ** (torch.arange(waves, dtype=torch.float64) / max(waves - 1, 1))
        self.frequency = nn.Parameter(run.float().repeat(count, 1))
        self.scale = scale
        self.size = count * (1 + 2 * waves)

    def forward(self, x):
        a = x.unsqueeze(-1) * self.frequency
        return torch.cat([x * self.scale, torch.sin(a).flatten(-2), torch.cos(a).flatten(-2)], -1)


def head(d, out):
    return nn.Sequential(nn.LayerNorm(d), nn.Linear(d, d), nn.ReLU(), nn.Linear(d, out))


# The forms of the trunk's attention (T3.4s, K125; docs/mimari/okuyan-model-olcek.md "2."): every row looks at every
# row (`full`, the work of a layer grows with the rows squared), the rows look at a few learned summaries that have
# looked at the rows (`summary`), or each row reads a sum of all the rows' keys and values taken once (`linear`). Who
# looks at whom is not written by hand in any of them: no neighbourhood, no order, no search structure.
ATTENTIONS = ('full', 'summary', 'linear')


class SummaryLayer(nn.Module):
    """A layer whose rows do not look at each other: `m` learned summary vectors look at the rows (m x N pairs), at
    each other (m^2) and go through a feed-forward of their own; then the rows look at the summaries (N x m) and go
    through their feed-forward. What a row holds for another (an occluder for what it hides) goes through the
    summaries. The rows' attention, norms and feed-forward are named as the full layer's (`nn.TransformerEncoderLayer`,
    norm first), so that a full model's can start them."""

    def __init__(self, d, heads, ff, m, camera=False):
        super().__init__()
        # With `camera` the rows look at the camera's row (the first) beside the summaries: the one row every row
        # needs, which the summaries would otherwise thin out among thousands.
        self.camera = camera
        self.summary = nn.Parameter(torch.randn(m, d))
        self.gather_norm = nn.LayerNorm(d)
        self.gather = nn.MultiheadAttention(d, heads, batch_first=True)
        self.mix_norm = nn.LayerNorm(d)
        self.mix = nn.MultiheadAttention(d, heads, batch_first=True)
        self.summary_norm = nn.LayerNorm(d)
        self.summary_ff = nn.Sequential(nn.Linear(d, ff), nn.ReLU(), nn.Linear(ff, d))
        self.lend_norm = nn.LayerNorm(d)
        self.self_attn = nn.MultiheadAttention(d, heads, batch_first=True)
        self.norm1, self.norm2 = nn.LayerNorm(d), nn.LayerNorm(d)
        self.linear1, self.linear2 = nn.Linear(d, ff), nn.Linear(ff, d)

    def forward(self, x, pad=None):
        h = self.norm1(x)
        s = self.summary.expand(len(x), -1, -1)
        q = self.gather_norm(s)
        s = s + self.gather(q, h, h, key_padding_mask=pad, need_weights=False)[0]
        q = self.mix_norm(s)
        s = s + self.mix(q, q, q, need_weights=False)[0]
        s = s + self.summary_ff(self.summary_norm(s))
        k = self.lend_norm(s)
        if self.camera:
            k = torch.cat([k, h[:, :1]], 1)
        x = x + self.self_attn(h, k, k, need_weights=False)[0]
        return x + self.linear2(F.relu(self.linear1(self.norm2(x))))


class LinearLayer(nn.Module):
    """A layer of linear attention: the keys through elu + 1, each head's sum of keys times values (a head's width
    squared) and sum of keys taken once over the rows; each row reads them with its query, divided by its query against
    the keys' sum. No pair of rows is compared. Named as the full layer, so that a full model's can start it."""

    def __init__(self, d, heads, ff):
        super().__init__()
        self.heads = heads
        self.self_attn = nn.MultiheadAttention(d, heads, batch_first=True)
        self.norm1, self.norm2 = nn.LayerNorm(d), nn.LayerNorm(d)
        self.linear1, self.linear2 = nn.Linear(d, ff), nn.Linear(ff, d)

    def forward(self, x, pad=None):
        B, N, d = x.shape
        H = self.heads
        h = self.norm1(x)
        q, k, v = F.linear(h, self.self_attn.in_proj_weight, self.self_attn.in_proj_bias).view(B, N, 3, H, d // H).unbind(2)
        q, k = F.elu(q) + 1.0, F.elu(k) + 1.0
        if pad is not None:
            k = k * (~pad)[:, :, None, None]
        kv = torch.einsum('bnhe,bnhf->bhef', k, v)
        z = k.sum(1)
        out = torch.einsum('bnhe,bhef->bnhf', q, kv) / (torch.einsum('bnhe,bhe->bnh', q, z)[..., None] + 1e-6)
        x = x + self.self_attn.out_proj(out.reshape(B, N, d))
        return x + self.linear2(F.relu(self.linear1(self.norm2(x))))


class Stack(nn.Module):
    """Layers of one of the new forms, called as `nn.TransformerEncoder` is."""

    def __init__(self, layers):
        super().__init__()
        self.layers = nn.ModuleList(layers)

    def forward(self, x, src_key_padding_mask=None):
        for layer in self.layers:
            x = layer(x, src_key_padding_mask)
        return x


def stack(attention, d, heads, ff, layers, m, camera=False):
    """`layers` layers of the form `attention`. The full form is PyTorch's encoder as it was: the earlier models load
    and answer as they did."""
    if attention == 'full':
        return nn.TransformerEncoder(nn.TransformerEncoderLayer(d, heads, ff, dropout=0.0, activation='relu', batch_first=True, norm_first=True), layers,
                                     enable_nested_tensor=False)
    if attention == 'summary':
        return Stack([SummaryLayer(d, heads, ff, m, camera) for _ in range(layers)])
    if attention == 'linear':
        return Stack([LinearLayer(d, heads, ff) for _ in range(layers)])
    raise ValueError(f'no attention {attention!r}; one of {", ".join(ATTENTIONS)}')


def layer_flops(attention, n, d, heads, ff, m, camera=False):
    """The operations (2 a multiply-add) of one layer over n rows, and those of them that are the attention's pairs
    (the rows against the rows, the summaries or the keys' sums). Norms and softmax are not counted."""
    if attention == 'full':
        pairs = 4 * n * n * d
        return 8 * n * d * d + pairs + 4 * n * d * ff, pairs
    if attention == 'summary':
        # The rows: their queries and outputs, and their keys and values for the summaries; the summaries: their
        # queries and outputs, their attention to each other, their feed-forward, and their keys and values for the
        # rows (and the camera's row's, with `camera`).
        c = 1 if camera else 0
        pairs = 4 * n * m * d + 4 * n * (m + c) * d + 4 * m * m * d
        return 8 * n * d * d + pairs + 4 * n * d * ff + 16 * m * d * d + 4 * c * d * d + 4 * m * d * ff, pairs
    e = d // heads
    pairs = 4 * n * d * e + 4 * n * d
    return 8 * n * d * d + pairs + 4 * n * d * ff, pairs


def mix(x):
    """A 32-bit hash of whole numbers held in 64 bits (products wrap; the low 32 bits are kept): the same steps a
    shader takes with 32-bit numbers."""
    x = x & 0xFFFFFFFF
    x = ((x ^ (x >> 16)) * 0x7FEB352D) & 0xFFFFFFFF
    x = ((x ^ (x >> 15)) * 0x846CA68B) & 0xFFFFFFFF
    return x ^ (x >> 16)


def view_keys(camera, seed):
    """A key a view from the seed and the bits of its camera's numbers: the same camera, the same key."""
    bits = camera.contiguous().view(torch.int32).long() & 0xFFFFFFFF
    key = torch.full((len(camera),), seed & 0xFFFFFFFF, dtype=torch.long, device=camera.device)
    for k in range(bits.shape[1]):
        key = mix((key ^ bits[:, k]) + 0x9E3779B9)
    return key


def uniform(key, r, kind, index):
    """A number in [0, 1) for each decision: from its view's key, the round, the decision's kind (0 a note's request,
    1 a read face's, 2 stopping, 3 going on whatever was decided, in training) and its place in the scene (`index`,
    by view); from nothing else."""
    h = mix(key + (r * 4 + kind + 1) * 0x9E3779B9)
    h = mix(h[:, None] ^ mix(index + 0x85EBCA6B))
    return (h >> 8).float() / 16777216.0


def pick(logp, u):
    """A choice from each row of log chances: by the random number `u` of each row, or the likeliest without one."""
    if u is None:
        return logp.argmax(-1)
    return (u[..., None] >= logp.detach().exp().cumsum(-1)).sum(-1).clamp_max(logp.shape[-1] - 1)


def entropy_of(logp):
    return -(logp.exp() * logp).sum(-1)


def entropy_of_logit(logit):
    """The entropy of a yes or no decision of this logit."""
    return F.softplus(logit) - torch.sigmoid(logit) * logit


class Reader(nn.Module):
    """The reading model. `config` holds what it was built with; `unit` is the length its coordinates are divided
    by (the deviation of the training scenes' coordinates), the eye's and the corners' alike."""

    def __init__(self, width=128, heads=4, layers=2, ff=256, run=16, piece=32, steps=4, near=(2, 8), fine=0, see=0, attention='full', summaries=0, camera=False):
        super().__init__()
        self.config = {'width': width, 'heads': heads, 'layers': layers, 'ff': ff, 'run': run, 'piece': piece, 'steps': steps, 'near': list(near), 'fine': fine,
                       'see': see, 'attention': attention, 'summaries': summaries, 'camera': camera}
        if attention == 'summary' and summaries < 1:
            raise ValueError('the summary attention takes --summaries, the summary vectors of a layer')
        self.near = list(near)
        d = width
        self.width, self.run, self.piece, self.steps, self.fine, self.see_layers = d, run, piece, steps, fine, see
        self.attention, self.summaries, self.heads, self.ff, self.layers, self.camera_key = attention, summaries, heads, ff, layers, camera
        # A read triangle's passes through the layers that see, counted in the trunk's passes (for the work).
        self.see_passes = see / layers
        self.register_buffer('unit', torch.ones(1))
        self.camera_numbers = Numbers(11, 8, math.pi / 3, math.pi / 3 * 128)
        # The scene's fixed numbers beside the camera's: the corners of its box, and its counts as powers of two.
        self.box_numbers = Numbers(24, 8, math.pi / 3, math.pi / 3 * 128)
        self.count_numbers = Numbers(3, 6, 2 * math.pi / 32, 2 * math.pi, scale=1.0 / 16)
        self.corner_numbers = Numbers(9, 8, math.pi / 3, math.pi / 3 * 128)
        # A record's place in the array (a share of its length), and its order numbers as they are.
        self.place_numbers = Numbers(1, 12, 2 * math.pi, 2 * math.pi * 2048)
        self.order_numbers = Numbers(3, 13, 2 * math.pi / 8192, math.pi, scale=1.0 / 1024)
        self.camera = nn.Sequential(nn.Linear(self.camera_numbers.size + self.box_numbers.size + self.count_numbers.size, d), nn.ReLU(), nn.Linear(d, d))
        raw = self.corner_numbers.size + self.place_numbers.size + self.order_numbers.size
        self.record = nn.Sequential(nn.Linear(raw, d), nn.ReLU(), nn.Linear(d, d))
        # The writer: a triangle's raw numbers to a short vector, a run's vectors in the array's order to a note.
        self.note_corners = Numbers(9, 8, math.pi / 3, math.pi / 3 * 128)
        self.note_place = Numbers(1, 12, 2 * math.pi, 2 * math.pi * 2048)
        self.note_order = Numbers(3, 13, 2 * math.pi / 8192, math.pi, scale=1.0 / 1024)
        self.note_record = nn.Sequential(nn.Linear(raw, d), nn.ReLU(), nn.Linear(d, piece))
        self.note = nn.Sequential(nn.Linear(run * (piece + 1), 2 * d), nn.ReLU(), nn.Linear(2 * d, d))
        self.note_kind = nn.Parameter(torch.zeros(d))
        if fine:
            # The note in two levels (T3.4r4, K120): a fine vector a run of `fine` triangles; a coarse vector (the
            # writer's `note`) a run of `run` fine vectors, each through a short vector as a triangle is.
            self.note_fine = nn.Sequential(nn.Linear(fine * (piece + 1), d), nn.ReLU(), nn.Linear(d, d))
            self.fine_piece = nn.Linear(d, piece)
            self.fine_kind = nn.Parameter(torch.zeros(d))
            self.open = head(d, 1)
        self.round = nn.Parameter(torch.zeros(steps + 1, d))
        self.trunk = stack(attention, d, heads, ff, layers, summaries, camera)
        if see:
            # The layers that see (T3.4r3, K120): after the reading, over the camera's vector and the read faces
            # alone; the score is read from them. Their attention is the trunk's form.
            self.see = stack(attention, d, heads, ff, see, summaries, camera)
        self.ask = head(d, fine or run)
        self.follow = head(d, 3 + 2 * len(near))
        self.stop = head(d, 1)
        self.value = head(d, 1)
        self.score = head(d, 1)
        with torch.no_grad():
            # The first requests are few, so that the cap is not reached before anything is learned.
            self.ask[-1].bias.fill_(-1.0)
            self.follow[-1].bias.copy_(torch.tensor([2.0, 0.0] + [-1.0] * (2 * len(near)) + [-3.0]))
            self.stop[-1].bias.fill_(-2.0)
            if fine:
                self.open[-1].bias.fill_(0.0)

    def judge(self, camera, tokens, valid):
        """The read faces' score logits: from their vectors, or with the layers that see, from what those layers make
        of them beside the camera's vector."""
        if not self.see_layers:
            return self.score(tokens).squeeze(-1)
        seq = torch.cat([camera, tokens], 1)
        pad = torch.cat([torch.zeros_like(valid[:, :1]), ~valid], 1)
        out = self.see(seq, src_key_padding_mask=pad if bool(pad.any()) else None)
        return self.score(out[:, 1:]).squeeze(-1)

    def pass_flops(self, n, layers=None):
        """The operations of a pass of n rows through `layers` layers (the trunk's by default), and of them the
        attention's pairs (`layer_flops`)."""
        total, pairs = layer_flops(self.attention, n, self.width, self.heads, self.ff, self.summaries, self.camera_key)
        k = self.layers if layers is None else layers
        return k * total, k * pairs

    def row_pairs(self, rows):
        """What a view of so many rows holds in a training pass, in the attention's pairs of the full form (the pair
        budget's unit, --pairs): the full form holds the pairs' weights where it is masked; the others hold a few
        thousand numbers a row (its vectors through the layers and passes), counted as 1,024 pairs."""
        return rows * rows if self.attention == 'full' else rows * 1024

    def span(self):
        """The triangles a vector of the note's top level covers."""
        return self.run * (self.fine or 1)

    def top_vectors(self, count):
        """The note's top-level vectors of scenes of `count` triangles."""
        return torch.div(count + self.span() - 1, self.span(), rounding_mode='floor')

    def encode(self, cell, scene, t, count):
        """The records of triangles `t` of scenes `scene`: their raw numbers through the record's layers."""
        corners = cell.tri[scene, t] / self.unit
        place = (t.float() / count.float())[:, None]
        order = torch.stack([t, cell.tri_face[scene, t], cell.tri_object[scene, t]], 1).float()
        return self.record(torch.cat([self.corner_numbers(corners), self.place_numbers(place), self.order_numbers(order)], 1))

    def write(self, cell, scenes):
        """The notes of `scenes` (K117): a vector for each run of `run` triangles of a scene's array, in the array's
        order, and which of them are of the scene (the scenes are padded to the longest). A note takes its scene
        alone: no camera, no other scene. In two levels (`fine`) also the fine vectors and which are of the scene:
        a coarse vector is written from its fine vectors, a fine vector from its triangles."""
        if self.fine:
            return self.write_two(cell, scenes)
        L = self.run
        count = cell.triangles[scenes]
        runs = (int(count.max()) + L - 1) // L
        t = torch.arange(runs * L, device=scenes.device)[None].expand(len(scenes), -1)
        there = t < count[:, None]
        t = torch.minimum(t, count[:, None] - 1)
        s = scenes[:, None].expand_as(t)
        corners = cell.tri[s, t] / self.unit
        place = (t.float() / count[:, None].float())[..., None]
        order = torch.stack([t, cell.tri_face[s, t], cell.tri_object[s, t]], -1).float()
        v = self.note_record(torch.cat([self.note_corners(corners), self.note_place(place), self.note_order(order)], -1)) * there[..., None]
        v = torch.cat([v, there[..., None].float()], -1).view(len(scenes), runs, L * (self.piece + 1))
        return self.note(v) + self.note_kind, there.view(len(scenes), runs, L)[:, :, 0]

    def write_two(self, cell, scenes):
        S, L, K = len(scenes), self.run, self.fine
        count = cell.triangles[scenes]
        groups = (int(count.max()) + L * K - 1) // (L * K)
        t = torch.arange(groups * L * K, device=scenes.device)[None].expand(S, -1)
        there = t < count[:, None]
        t = torch.minimum(t, count[:, None] - 1)
        s = scenes[:, None].expand_as(t)
        corners = cell.tri[s, t] / self.unit
        place = (t.float() / count[:, None].float())[..., None]
        order = torch.stack([t, cell.tri_face[s, t], cell.tri_object[s, t]], -1).float()
        v = self.note_record(torch.cat([self.note_corners(corners), self.note_place(place), self.note_order(order)], -1)) * there[..., None]
        v = torch.cat([v, there[..., None].float()], -1).view(S, groups * L, K * (self.piece + 1))
        fine_there = there.view(S, groups * L, K)[:, :, 0]
        fine = self.note_fine(v) + self.fine_kind
        u = self.fine_piece(fine) * fine_there[..., None]
        u = torch.cat([u, fine_there[..., None].float()], -1).view(S, groups, L * (self.piece + 1))
        return self.note(u) + self.note_kind, fine_there.view(S, groups, L)[:, :, 0], fine, fine_there

    def episode(self, cell, views, cap, draw=None, explore=0.0, notes=None):
        """The queries of `views` (indices of the cell's views), together: the rounds, and each face's score. `draw`:
        a key a view, by which its decisions are drawn (`uniform`); without it each decision is the likeliest.
        `explore`: the share of the views that go on past a decision to stop (training alone). `notes`: the views'
        notes as `write` gives them, if they are written already (a scene's note is written once, at its loading)."""
        dev = views.device
        B, d, L = len(views), self.width, self.run
        scene = cell.view_scene[views]
        T = cell.triangles[scene]
        Tm = int(T.max())
        Fm, Om = cell.faces_most, cell.objects_most
        at = torch.arange(Tm, device=dev)
        inside = at[None] < T[:, None]
        tri_face, tri_object = cell.tri_face[scene][:, :Tm], cell.tri_object[scene][:, :Tm]
        face_object, face_first, face_size = cell.face_object[scene], cell.face_first[scene], cell.face_size[scene]
        budget = (cap * T).floor().long().clamp_min(1)
        # The notes of the views' scenes: written from the scene alone, the same for every view of a scene.
        if notes is None:
            own, which = torch.unique(scene, return_inverse=True)
            notes = tuple(w[which] for w in self.write(cell, own))
        if self.fine:
            # The fine vectors: they enter the passes once their coarse vector opens them (`opened`, from the round
            # after `opened_at`); `fstate` holds what the passes made of them.
            notes, real, fstate, fine_real = notes
            Cf, FK = fstate.shape[1], self.fine
            fstate = fstate.clone()
            coarse_open = torch.zeros(B, notes.shape[1], dtype=torch.bool, device=dev)
            opened = torch.zeros(B, Cf, dtype=torch.bool, device=dev)
            opened_at = torch.full((B, Cf), -1, dtype=torch.long, device=dev)
            open_key = None if draw is None else mix(draw + 0x68E31DA4)
        else:
            notes, real = notes
        C = notes.shape[1]
        camera = cell.camera[views]
        camera = torch.cat([camera[:, :3] / self.unit, camera[:, 3:]], 1)
        about = torch.cat([self.camera_numbers(camera), self.box_numbers(cell.box[scene] / self.unit), self.count_numbers(cell.counts[scene].log2())], 1)
        x = torch.cat([self.camera(about)[:, None], notes], 1)
        # A face's vector: the sum of its read triangles' records, then what the passes make of it. `held`: how many
        # of its triangles are read.
        state = x.new_zeros(B, Fm + 1, d)
        held = torch.zeros(B, Fm + 1, device=dev)
        read = torch.zeros(B, Tm, dtype=torch.bool, device=dev)
        born = torch.zeros(B, Tm, dtype=torch.long, device=dev)
        alive = torch.ones(B, dtype=torch.bool, device=dev)
        last = torch.zeros(B, dtype=torch.long, device=dev)
        first = torch.zeros(B, 1, dtype=torch.long, device=dev)
        rounds = []
        most = 0
        for r in range(self.steps + 1):
            has = held[:, :Fm] > 0
            n = has.sum(1)
            N = int(n.max())
            most = max(most, N)
            seq = torch.cat([x[:, :1] + self.round[r], x[:, 1:]], 1)
            pad = torch.cat([first > 0, ~real], 1)
            M = 0
            if self.fine:
                m = opened.sum(1)
                M = int(m.max())
                if M:
                    forder = opened.to(torch.uint8).argsort(dim=1, descending=True, stable=True)[:, :M]
                    fvalid = torch.arange(M, device=dev)[None] < m[:, None]
                    findex = forder[..., None].expand(-1, -1, d)
                    fbefore = fstate.gather(1, findex)
                    seq = torch.cat([seq, fbefore], 1)
                    pad = torch.cat([pad, ~fvalid], 1)
            most = max(most, N + M)
            if N:
                order = has.to(torch.uint8).argsort(dim=1, descending=True, stable=True)[:, :N]
                valid = torch.arange(N, device=dev)[None] < n[:, None]
                index = order[..., None].expand(-1, -1, d)
                before = state.gather(1, index)
                seq = torch.cat([seq, before], 1)
                pad = torch.cat([pad, ~valid], 1)
            # Without padding (a view alone, as a large scene's are) the attention takes no mask, and PyTorch may
            # take its kernel that does not hold the pairs' weights: the same result in less memory.
            out = self.trunk(seq, src_key_padding_mask=pad if bool(pad.any()) else None)
            # A view that is done keeps its vectors as its last pass left them.
            x = torch.where(alive[:, None, None], out[:, :1 + C], x)
            if M:
                # A padding slot points at an unopened fine vector and writes back its own value.
                fstate = fstate.scatter(1, findex, torch.where((alive[:, None] & fvalid)[..., None], out[:, 1 + C:1 + C + M], fbefore))
            if N:
                tokens = torch.where((alive[:, None] & valid)[..., None], out[:, 1 + C + M:], before)
                state = state.scatter(1, index, tokens * valid[..., None])
            last = torch.where(alive, torch.full_like(last, r), last)
            if r == self.steps:
                break
            step = {}
            if r >= 1:
                logit = self.stop(x[:, 0]).squeeze(-1)
                stop = logit > 0 if draw is None else uniform(draw, r, 2, first).squeeze(1) < torch.sigmoid(logit.detach())
                # In training a share of the views goes on whatever was decided: the later rounds stay trained, and
                # what going on brings stays known to the decision.
                if explore and draw is not None:
                    stop = stop & (uniform(draw, r, 3, first).squeeze(1) >= explore)
                # Each read face's score had the view finished here: what going on is set against (`view_scores`).
                with torch.no_grad():
                    now = x.new_full((B, Fm + 1), -math.inf)
                    if N:
                        now = now.scatter(1, torch.where(valid, order, Fm), self.judge(x[:, :1], tokens, valid))
                step['value'] = self.value(x[:, 0]).squeeze(-1)
                step['stop_logit'] = logit
                step['stop_entropy'] = entropy_of_logit(logit)
                step['deciding'] = alive
                step['went'] = alive & ~stop
                step['now_logit'] = now[:, :Fm]
                alive = alive & ~stop
            if self.fine:
                # Each coarse vector not yet open decides whether it opens; its fine vectors ask from this round on,
                # each with its coarse vector beside it, and enter the passes from the next.
                olog = self.open(x[:, 1:]).squeeze(-1)
                can_open = real & ~coarse_open & alive[:, None]
                ochance = torch.sigmoid(olog.detach())
                at_c = torch.arange(C, device=dev)[None].expand(B, -1)
                new_open = (olog > 0 if draw is None else uniform(open_key, r, 0, at_c) < ochance) & can_open
                coarse_open = coarse_open | new_open
                newly = new_open.repeat_interleave(self.run, dim=1)[:, :Cf] & fine_real
                opened_at = torch.where(newly, torch.full_like(opened_at, r), opened_at)
                opened = opened | newly
                step.update(open_logit=olog, can_open=can_open, new_open=new_open)
                step['open_entropy'] = (entropy_of_logit(olog) * can_open).sum() / can_open.sum().clamp_min(1)
                ctx = fstate + x[:, 1:].repeat_interleave(self.run, dim=1)[:, :Cf]
                logit = self.ask(ctx).reshape(B, Cf * FK)[:, :Tm]
                askable = opened.repeat_interleave(FK, dim=1)[:, :Tm]
            else:
                # The notes' requests: of each triangle of a note's own run that is not read yet, whether it is read.
                logit = self.ask(x[:, 1:]).reshape(B, C * L)[:, :Tm]
                askable = inside
            unread = inside & ~read & alive[:, None] & askable
            chance = torch.sigmoid(logit.detach())
            want = logit > 0 if draw is None else uniform(draw, r, 0, at[None].expand(B, -1)) < chance
            asked = want & unread
            step.update(round=r, ask_logit=logit, unread=unread, asked=asked)
            step['ask_entropy'] = (entropy_of_logit(logit) * unread).sum() / unread.sum().clamp_min(1)
            # The read faces' requests: nothing; the rest of the face; the triangles next to the face in the array,
            # after it or before it (`near`); the rest of the object. All but the last are runs of the array.
            obj_mask = torch.zeros(B, Tm, dtype=torch.bool, device=dev)
            lo = hi = torch.zeros(B, 0, dtype=torch.long, device=dev)
            if N:
                follow_logp = F.log_softmax(self.follow(tokens), -1)
                able = valid & alive[:, None]
                c = pick(follow_logp, None if draw is None else uniform(draw, r, 1, order)) * able
                start = face_first.gather(1, order)
                end = start + face_size.gather(1, order)
                K = len(self.near)
                lo, hi = torch.where(c == 1, start, 0), torch.where(c == 1, end, 0)
                for j, k in enumerate(self.near):
                    lo, hi = torch.where(c == 2 + j, end, lo), torch.where(c == 2 + j, end + k, hi)
                    lo, hi = torch.where(c == 2 + K + j, start - k, lo), torch.where(c == 2 + K + j, start, hi)
                hi = torch.minimum(hi.clamp_min(0), T[:, None])
                lo = torch.minimum(lo.clamp_min(0), hi)
                whole, to = c == 2 + 2 * K, face_object.gather(1, order)
                obj_asked = torch.zeros(B, Om + 1, dtype=torch.bool, device=dev).scatter_(1, torch.where(whole, to, Om), True)
                obj_asked[:, Om] = False
                obj_mask = obj_asked.gather(1, tri_object)
                step.update(follow_logp=follow_logp.gather(-1, c[..., None]).squeeze(-1) * able, whole=whole, to=to)
                step['follow_entropy'] = (entropy_of(follow_logp) * able).sum() / able.sum().clamp_min(1)
            # How many requests ask for each triangle; what is asked for and not yet read is read, up to the cap. Past
            # the cap the model's own order decides: what the read faces ask for first, then the notes' requests from
            # the likeliest down; equal ones in the array's order.
            one = torch.ones_like(lo)
            runs = torch.zeros(B, Tm + 1, dtype=torch.long, device=dev).scatter_add_(1, lo, one).scatter_add_(1, hi, -one).cumsum(1)[:, :Tm]
            new = ((runs > 0) | obj_mask | asked) & ~read & inside
            first_of = torch.where(new, torch.where((runs > 0) | obj_mask, torch.full_like(chance, 2.0), chance), torch.full_like(chance, -1.0))
            place = torch.empty_like(born).scatter_(1, first_of.argsort(dim=1, descending=True, stable=True), at[None].expand(B, -1))
            new = new & (place < (budget - read.sum(1)).clamp_min(0)[:, None])
            step.update(lo=lo, hi=hi, new=new, obj_new=obj_mask & new, cover=(runs + obj_mask.long() + asked.long()).clamp_min(1))
            rounds.append(step)
            # A view that reads nothing new is done.
            alive = alive & new.any(1)
            if not bool(alive.any()):
                break
            b, t = new.nonzero(as_tuple=True)
            f = tri_face[b, t]
            state = state.index_put((b, f), self.encode(cell, scene[b], t, T[b]), accumulate=True)
            held = held.index_put((b, f), torch.ones(len(b), device=dev), accumulate=True)
            read = read | new
            born = torch.where(new, torch.full_like(born, r + 1), born)
        # The score of each face of which something was read.
        has = held[:, :Fm] > 0
        n = has.sum(1)
        N = int(n.max())
        face_logit = x.new_full((B, Fm + 1), -math.inf)
        if N:
            order = has.to(torch.uint8).argsort(dim=1, descending=True, stable=True)[:, :N]
            valid = torch.arange(N, device=dev)[None] < n[:, None]
            logit = self.judge(x[:, :1], state.gather(1, order[..., None].expand(-1, -1, d)), valid)
            face_logit = face_logit.scatter(1, torch.where(valid, order, Fm), logit)
        return {'face_logit': face_logit[:, :Fm], 'read': read, 'born': born, 'last': last, 'rounds': rounds, 'triangles': T, 'scene': scene,
                'tri_face': tri_face, 'tri_object': tri_object, 'most': most, 'top': real.sum(1),
                'opened_at': opened_at if self.fine else None, 'fine_count': (fine_real.long() * (opened_at >= 0)).sum(1) if self.fine else None}


def note_passes(ep, end):
    """By view, the passes of the note's vectors through the layers up to pass `end`: each top-level vector every
    pass; in two levels each fine vector every pass after the round in which it was opened."""
    passes = ep['top'].float() * (end + 1).float()
    if ep['opened_at'] is not None:
        at = ep['opened_at']
        passes = passes + ((end[:, None] - at) * ((at >= 0) & (at < end[:, None]))).sum(1).float()
    return passes


def view_scores(model, cell, views, ep, args, work=None):
    """A batch's losses and each view's numbers: the scores' loss over the read faces, the decisions' loss by their
    credits, the value's loss, the mean entropy of the decisions; and by view its score, the share of its visible
    area it read, the shares of triangles read, of the read triangles' passes and of the note's passes, and its
    rounds. `work`: the work term's weight, if not the arguments' (it rises through a training's first epochs with
    --work-rise)."""
    B = len(views)
    work = args.work if work is None else work
    Fm, Om = cell.faces_most, cell.objects_most
    steps = model.steps
    y, area = cell.seen_d[views], cell.area_d[views]
    read_face = ep['face_logit'] > -math.inf
    weight = V.loss_weights(y.float(), area, None, 1.0) * (torch.arange(Fm, device=y.device)[None] < cell.faces[ep['scene']][:, None])
    bce = F.binary_cross_entropy_with_logits(torch.where(read_face, ep['face_logit'], torch.zeros_like(ep['face_logit'])), y.float(), reduction='none')
    known = weight * read_face
    supervised = (bce * known).sum() / known.sum().clamp_min(1.0)
    read, T, tri_face, tri_object = ep['read'], ep['triangles'], ep['tri_face'], ep['tri_object']
    with torch.no_grad():
        miss = -math.log(args.miss)
        loss = bce.detach()
        scale = weight.sum(1)
        # What a face's loss is divided by: the weight of every face of the scene; with --visible-norm (T3.4s,
        # okuyan-model-olcumleri-2.md "9.15") a visible face's by the weight of the view's visible faces, so that a
        # visible area missed costs alike in a small scene and a large one, as K73 measures it.
        div = torch.where(y, (weight * y).sum(1, keepdim=True).clamp_min(1.0), scale[:, None]) if getattr(args, 'visible_norm', False) else scale[:, None]
        # What reading a face added to the view's score, against leaving it unread: a visible face is no longer
        # missed, a hidden one is there to be listed by mistake. Shared among the face's read triangles.
        gain = torch.where(y, weight * (miss - loss.clamp_max(miss)), -loss) * read_face / div
        per_face = torch.zeros(B, Fm + 1, device=read.device).scatter_add(1, tri_face, read.float())
        gain = F.pad(gain / per_face[:, :Fm].clamp_min(1.0), (0, 1))
        passes = ((ep['last'][:, None] - ep['born'] + 1).clamp_min(0) + model.see_passes) * read
        worth = (gain.gather(1, tri_face) - work * (1.0 + args.compute * passes / steps) / T[:, None]) * read
        read_share = read.sum(1) / T
        pass_share = passes.sum(1) / (steps * T)
        # The note's vectors go through every pass of the view: no request's doing, so no request is charged.
        note_share = note_passes(ep, ep['last']) / (steps * T)
        total = area.sum(1)
        found = torch.where(total > 0, (area * (y & read_face)).sum(1) / total.clamp_min(1e-30), torch.ones_like(total))
        view_loss = (torch.where(y, weight * torch.where(read_face, loss.clamp_max(miss), torch.full_like(loss, miss)), loss * read_face) / div).sum(1)
        score = -view_loss - work * (read_share + args.compute * (pass_share + note_share))

        def finished_at(r, logit):
            """Each view's score had it finished at its decision of round `r`: its faces scored as they stood
            (`logit`), the triangles of the later rounds not read, the later passes not done."""
            got = logit > -math.inf
            then = F.binary_cross_entropy_with_logits(torch.where(got, logit, torch.zeros_like(logit)), y.float(), reduction='none')
            lost = (torch.where(y, weight * torch.where(got, then.clamp_max(miss), torch.full_like(then, miss)), then * got) / div).sum(1)
            had = read & (ep['born'] <= r)
            through = (((r - ep['born'] + 1).clamp_min(0) + model.see_passes) * had).sum(1) / (steps * T)
            notes = note_passes(ep, torch.full_like(ep['last'], r)) / (steps * T)
            return -lost - work * (had.sum(1) / T + args.compute * (through + notes))
        # What a triangle that was not read would have added to the score, before its work: its share of what its
        # face adds if the face is visible (with the loss the face got from its other triangles; none if the face
        # was missed), nothing if the face is hidden.
        size = F.pad(cell.face_size[ep['scene']].float().clamp_min(1.0), (0, 1), value=1.0)
        would = (F.pad(torch.where(y, weight * (miss - loss.clamp_max(miss) * read_face), torch.zeros_like(loss)) / div, (0, 1)) / size).gather(1, tri_face)
    policy = supervised.new_zeros(())
    value = supervised.new_zeros(())
    entropy = supervised.new_zeros(())
    credited = torch.zeros(B, device=read.device)
    for step in ep['rounds']:
        # A triangle read in this round is worth its share to each request of the round that asked for it.
        share = worth / step['cover'] * step['new']
        mine = share * step['asked']
        credited = credited + mine.sum(1)
        # A note's request is trained by what reading the triangle pays against leaving it: what it was worth if the
        # note's request read it; else what it would have added, less the work it would have been. The chance of
        # the request goes up where that is positive and down where it is negative, by its size (as a share of
        # the scene's triangles, in the units of the scores' loss). A request that is sure and wrong is still
        # moved: with the chance of the decision taken alone, a request that reached 1 could not come down.
        with torch.no_grad():
            cost = work * (1.0 + args.compute * ((ep['last'][:, None] - step['round']).clamp_min(0) + model.see_passes) / steps) / T[:, None]
            pay = torch.where(step['asked'] & step['new'], worth, would - cost)
            heavy = pay.abs() * (scale / T)[:, None] * step['unread']
        step['pay'] = pay
        policy = policy + args.ask * (heavy * F.binary_cross_entropy_with_logits(step['ask_logit'], (pay > 0).float(), reduction='none')).sum()
        entropy = entropy + step['ask_entropy']
        if 'open_logit' in step:
            # A coarse vector's opening is trained by what it opens: of its triangles not read before the round, what
            # reading those worth reading pays (read, what it was worth; unread, what it would have added less its
            # work), less the passes its fine vectors then go through. Up where that is positive, down where not.
            with torch.no_grad():
                r0, C = step['round'], step['open_logit'].shape[1]
                at = torch.arange(read.shape[1], device=read.device)
                fresh = (at[None] < T[:, None]) & ~((ep['born'] > 0) & (ep['born'] <= r0))
                span = model.fine * model.run
                group = torch.div(at, span, rounding_mode='floor')[None].expand(B, -1)
                worth_it = torch.zeros(B, C, device=read.device).scatter_add(1, group, pay.clamp_min(0) * fresh)
                there = (T[:, None] - torch.arange(C, device=read.device)[None] * span).clamp(0, span)
                fines = torch.div(there + model.fine - 1, model.fine, rounding_mode='floor')
                gain = worth_it - work * args.compute * fines * (ep['last'][:, None] - r0).clamp_min(0) / (steps * T[:, None])
            step['open_gain'] = gain
            policy = policy + args.ask * (gain.abs() * (scale / T)[:, None] * step['can_open'] * F.binary_cross_entropy_with_logits(step['open_logit'], (gain > 0).float(), reduction='none')).sum()
            entropy = entropy + step['open_entropy']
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
            # Going on is trained by what it paid: the view's score against the score of finishing at this
            # decision. The chance of stopping falls where going on paid and rises where it cost, by its size. A
            # view that stopped has nothing to set against: the views made to go on (`--explore`) stand for it.
            with torch.no_grad():
                step['now_score'] = finished_at(step['round'], step['now_logit'])
                step['gain'] = (score - step['now_score']) * step['went']
            policy = policy + args.stop * (step['gain'].abs() * F.binary_cross_entropy_with_logits(step['stop_logit'], (step['gain'] < 0).float(), reduction='none')).sum()
            value = value + ((step['value'] - score) ** 2 * deciding).sum()
            entropy = entropy + (step['stop_entropy'] * deciding).sum() / deciding.sum().clamp_min(1)
    numbers = {'score': score, 'found': found, 'read': read_share, 'passes': pass_share, 'note': note_share, 'rounds': ep['last'].float(), 'worth': worth.sum(1),
               'credited': credited}
    return supervised, policy / B, value / B, entropy / max(len(ep['rounds']), 1), numbers


def make_model(config):
    """A model of a saved build: the reading model of many levels (`levels.py`, T3.4t2) or of one."""
    if config.get('levels'):
        import levels
        return levels.Levels(**{k: v for k, v in config.items() if k != 'levels'})
    return Reader(**config)


def cap_of(model, args):
    """The cap of a view's reads: the triangles at most for the model of many levels, a share of the scene's else."""
    return args.cap_rows if getattr(model, 'levels', False) else args.cap


def scores_of(model, cell, views, ep, args, work=None):
    """A batch's losses and its views' numbers by the model's own scoring."""
    if getattr(model, 'levels', False):
        return model.view_scores(cell, views, ep, args, work)
    return view_scores(model, cell, views, ep, args, work)


def release(device, args):
    """Gives PyTorch's cached memory back. With --memory the card is shared: the cache is emptied once it holds three
    quarters of the share; else as `visibility.release`."""
    if device.type == 'cuda' and args.memory:
        if torch.cuda.memory_reserved(device) > 0.75 * args.memory * torch.cuda.get_device_properties(device).total_memory:
            torch.cuda.empty_cache()
    else:
        V.release(device)


def piece_size(model, cell, args, grad=True, lately=None):
    """The views a pass takes together: their attention's pairs within the pair budget (four times it without
    gradients). A view's records are taken at the cap, or, once the cell's views have been seen (`lately`: the most
    records of the last pieces), at a margin over the most they had."""
    if getattr(model, 'levels', False):
        most = model.rows_most(cell, args.cap_rows, lately)
        return max(1, min(args.batch if grad else 4 * args.batch, int((args.pairs if grad else 4 * args.pairs) // model.row_pairs(most))))
    records = min(cell.faces_most, int(args.cap * cell.triangles_most)) + (-(-cell.triangles_most // model.fine) if model.fine else 0)
    if lately is not None and len(lately) >= 4:
        records = min(records, int(1.3 * max(lately)) + 64)
    most = 1 + -(-cell.triangles_most // model.span()) + records
    return max(1, min(args.batch if grad else 4 * args.batch, int((args.pairs if grad else 4 * args.pairs) // model.row_pairs(most))))


def epoch_counts(cells, hard, args):
    """The views an epoch shows, by source: of each training cell `--views` (all with 0); of the hard pool (K119) the
    share `--hard-share` of the epoch, its cells in proportion to their views (the largest remainders rounded up), so
    that each pool view has the same chance to be shown."""
    counts = {name: min(args.views, c.views) if args.views else c.views for name, c in cells.items()}
    if hard:
        total = round(args.hard_share / (1.0 - args.hard_share) * sum(counts.values()))
        sizes = np.array([c.views for c in hard.values()], dtype=np.int64)
        exact = total * sizes / sizes.sum()
        got = np.floor(exact).astype(np.int64)
        got[np.argsort(-(exact - got), kind='stable')[:total - int(got.sum())]] += 1
        counts.update({f'hard:{name}': int(n) for name, n in zip(hard, got)})
    return counts


def epoch_batches(sources, counts, batch, rng):
    """An epoch's batches in a random order: of each source its count of views, drawn evenly without a view twice
    while the source has views enough (past that, the source's views again in a new order)."""
    batches = []
    for key, c in sources.items():
        n = counts[key]
        order = rng.permutation(c.views)[:n]
        while len(order) < n:
            order = np.concatenate([order, rng.permutation(c.views)[:n - len(order)]])
        batches += [(key, order[i:i + batch]) for i in range(0, len(order), batch)]
    return [batches[j] for j in rng.permutation(len(batches))]


def train(model, cells, args, device, hard=None):
    """The training on the cells of `--train` and, with `hard`, the hard pool's cells (K119)."""
    params = [p for n, p in model.named_parameters() if not n.endswith('frequency')]
    waves = [p for n, p in model.named_parameters() if n.endswith('frequency')]
    opt = torch.optim.AdamW([{'params': params, 'weight_decay': 1e-4}, {'params': waves, 'weight_decay': 0.0}], lr=args.lr)
    rng = np.random.default_rng(args.seed)
    generator = torch.Generator(device=device).manual_seed(args.seed)
    sources = {**cells, **{f'hard:{name}': c for name, c in (hard or {}).items()}}
    counts = epoch_counts(cells, hard, args)
    steps = args.epochs * sum(math.ceil(n / args.batch) for n in counts.values())
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=args.lr, total_steps=max(steps, 1))
    if hard:
        pool = sum(c.views for c in hard.values())
        shown = sum(n for key, n in counts.items() if key.startswith('hard:'))
        log(f'hard pool: {pool} views ({", ".join(f"{name} {c.views}" for name, c in hard.items())}); an epoch shows {shown} of them and {sum(counts.values()) - shown} others '
            f'({shown / sum(counts.values()):.3f} of the epoch), a pool view {shown / pool:.3f} times an epoch')
    t0 = time.time()
    history = []
    lately = {key: collections.deque(maxlen=32) for key in sources}
    for epoch in range(args.epochs):
        model.train()
        # The work term's weight rises from nothing: a model that reads little before it scores well stops looking.
        work = args.work * min(1.0, epoch / args.work_rise) if args.work_rise else args.work
        sums, seen, most, spent, norms = {}, {}, 0, {}, []
        for name, part in epoch_batches(sources, counts, args.batch, rng):
            cell = sources[name]
            began = time.time()
            # A batch whose piece does not fit the card (a large scene's view far larger than the last pieces') is
            # taken again from its start in pieces of half the size; its numbers count once.
            limit = None
            while True:
                size = piece_size(model, cell, args, lately=lately[name])
                size = min(size, limit) if limit else size
                opt.zero_grad()
                got, highest, records = {}, 0, []
                try:
                    for i in range(0, len(part), size):
                        views = torch.tensor(part[i:i + size], dtype=torch.long, device=device)
                        # A new key a view each time it is shown: the training's decisions differ from epoch to epoch.
                        keys = torch.randint(0, 2 ** 32, (len(views),), generator=generator, device=device)
                        ep = model.episode(cell, views, cap_of(model, args), draw=keys, explore=args.explore)
                        supervised, policy, value, entropy, numbers = scores_of(model, cell, views, ep, args, work)
                        loss = supervised + args.policy * policy + args.value * value - args.entropy * entropy
                        (loss * (len(views) / len(part))).backward()
                        highest = max(highest, ep['most'])
                        records.append(ep['most'])
                        for key, x in (('supervised', supervised), ('policy', policy), ('value', value), ('entropy', entropy)):
                            got[key] = got.get(key, 0.0) + float(x) * len(views)
                        for key, x in numbers.items():
                            got[key] = got.get(key, 0.0) + float(x.sum())
                        del ep, supervised, policy, value, entropy, numbers, loss
                        release(device, args)
                    fitted = True
                except torch.cuda.OutOfMemoryError:
                    if size == 1:
                        raise
                    fitted = False
                if fitted:
                    break
                ep = supervised = policy = value = entropy = numbers = loss = None
                opt.zero_grad(set_to_none=True)
                torch.cuda.empty_cache()
                limit = max(1, size // 2)
                log(f'epoch {epoch + 1} | {name} | a piece of {size} views did not fit; the batch again in pieces of {limit}')
            most = max(most, highest)
            lately[name].extend(records)
            own = sums.setdefault(name, {})
            for key, x in got.items():
                own[key] = own.get(key, 0.0) + x
            seen[name] = seen.get(name, 0) + len(part)
            norms.append(float(torch.nn.utils.clip_grad_norm_(model.parameters(), args.clip)))
            opt.step()
            sched.step()
            spent[name] = spent.get(name, 0.0) + time.time() - began
        passed = time.time() - t0
        row = {'epoch': epoch + 1, 'seconds': passed, 'work': work, 'cells': {name: {**{k: x / seen[name] for k, x in own.items()}, 'views': seen[name], 'seconds': spent[name]} for name, own in sums.items()}}
        history.append(row)
        held = torch.cuda.max_memory_reserved(device) / 2 ** 30 if device.type == 'cuda' else 0.0
        for name, own in row['cells'].items():
            more = f' | read / visible {own["ratio"]:.2f} | rows {own["rows"]:.0f} | opened {own["opened"]:.1f}' if 'ratio' in own else ''
            log(f'epoch {epoch + 1} | {name} | loss {own["supervised"]:.4f} | score {own["score"]:.4f} | found {own["found"]:.4f} | read {own["read"]:.4f} | passes {own["passes"]:.4f} | rounds {own["rounds"]:.2f}{more} | policy {own["policy"]:.4f} | value {own["value"]:.4f} | entropy {own["entropy"]:.3f} | {own["views"]} views {own["seconds"]:.0f} s')
        log(f'epoch {epoch + 1}: {passed:.0f} s, work weight {work:g}, most records in a view {most}, gradient norm {np.mean(norms):.2f} (most {np.max(norms):.2f}), memory held at most {held:.1f} GB')
        torch.save({'config': model.config, 'state': model.state_dict(), 'epoch': epoch + 1}, os.path.join(args.out, 'model.pt'))
    return history, time.time() - t0


@torch.no_grad()
def evaluate(model, cell, args, device, views=None, drawn=None):
    """The model's answers to a cell's views, each decision the likeliest (K121; with --drawn, drawn by the view's key
    of the seed and its camera): by view the scores of the scene's faces (-1 for a face not read, which no threshold
    lists) and the view's numbers."""
    model.eval()
    drawn = args.drawn if drawn is None else drawn
    views = np.arange(cell.views) if views is None else np.asarray(views)
    p = np.full((len(views), cell.faces_most), -1.0, dtype=np.float32)
    numbers = {}
    lately = collections.deque(maxlen=32)
    i, limit = 0, None
    while i < len(views):
        size = piece_size(model, cell, args, grad=False, lately=lately)
        size = min(size, limit) if limit else size
        part = torch.tensor(views[i:i + size], dtype=torch.long, device=device)
        # The piece's size follows the last pieces' views; a view far larger than they (a large scene seen from
        # afar) may not fit beside them. The piece is then taken again in halves: a view's answer does not depend
        # on the views beside it.
        try:
            ep = model.episode(cell, part, cap_of(model, args), draw=view_keys(cell.camera[part], args.seed) if drawn else None)
            _, _, _, _, own = scores_of(model, cell, part, ep, args)
        except torch.cuda.OutOfMemoryError:
            if size == 1:
                raise
            ep = own = None
            limit = max(1, size // 2)
        if ep is None:
            torch.cuda.empty_cache()
            continue
        lately.append(ep['most'])
        logit = ep['face_logit']
        p[i:i + len(part)] = torch.where(logit > -math.inf, torch.sigmoid(logit), torch.full_like(logit, -1.0)).cpu().numpy()
        for key, x in own.items():
            numbers.setdefault(key, []).append(x.cpu().numpy())
        i += len(part)
        del ep
        release(device, args)
    return p, {key: np.concatenate(x) for key, x in numbers.items()}


def hosts_of(cell, views, p):
    """The views as the metrics of `visibility.py` take them: every face of the scene is a candidate."""
    out = []
    for k, v in enumerate(views):
        s = int(cell.scene_host[v])
        f = int(cell.faces_host[s])
        area = cell.area_host[v, :f].astype(np.float64)
        out.append({'y': cell.seen_host[v, :f], 'area': area, 'object': cell.face_object_host[s, :f], 'total': float(area.sum()), 'p': p[k, :f],
                    'scene': f'{cell.split}:{cell.names[s]}'})
    return out


def report_of(model, splits, args, device, history, seconds):
    """Every split's views answered; the thresholds chosen on the fresh scenes by groups of as many scenes as the
    test has of the cell (K79); the rows by tier, split and cell. Then the scores apart from the reading: of the
    visible area a view read, the share its list keeps at fixed thresholds, and the list's size and precision. A tier
    that the reading alone misses says nothing of the scores; these rows do."""
    rng = np.random.default_rng([args.seed, 0x7265])
    hosted, numbers = {}, {}
    log(f'the report\'s decisions: {"drawn" if args.drawn else "the likeliest"}')
    for split, cells in splits.items():
        for name, cell in cells.items():
            views = np.arange(cell.views)
            if split in ('train', 'hard') and args.train_sample and cell.views > args.train_sample:
                views = np.sort(rng.permutation(cell.views)[:args.train_sample])
            p, own = evaluate(model, cell, args, device, views)
            hosted[split, name] = hosts_of(cell, views, p)
            numbers[split, name] = own
            kinds = cell.kind_host[views]
            log(f'{split} | {name} | {len(views)} views | score {own["score"].mean():.4f} | visible area read {own["found"].mean():.4f} (worst 5% {np.sort(own["found"])[:max(1, math.ceil(0.05 * len(views)))].mean():.4f}) | '
                f'triangles read {own["read"].mean():.4f} (most {own["read"].max():.4f}) | passes {own["passes"].mean():.4f} | the note\'s {own["note"].mean():.4f} | rounds {own["rounds"].mean():.2f}' +
                (f' | read / visible triangles {own["ratio"].mean():.2f} (median {np.median(own["ratio"]):.2f}, highest 5% {np.sort(own["ratio"])[-max(1, math.ceil(0.05 * len(views))):].mean():.2f}) | rows a pass at most {own["rows"].mean():.0f} (most {own["rows"].max():.0f}) | groups opened {own["opened"].mean():.1f}' if 'ratio' in own else ''))
            for k, word in enumerate(POSES):
                if (kinds == k).any():
                    log(f'    {word} ({int((kinds == k).sum())} views): visible area read {own["found"][kinds == k].mean():.4f} | triangles read {own["read"][kinds == k].mean():.4f} | rounds {own["rounds"][kinds == k].mean():.2f}')
            if split == 'test':
                # The other way of deciding, for the gap between the likeliest decisions and the drawn ones.
                _, other = evaluate(model, cell, args, device, views, drawn=not args.drawn)
                log(f'    decisions {"the likeliest" if args.drawn else "drawn"}: score {other["score"].mean():.4f} | visible area read {other["found"].mean():.4f} (worst 5% {np.sort(other["found"])[:max(1, math.ceil(0.05 * len(views)))].mean():.4f}) | '
                    f'triangles read {other["read"].mean():.4f} | rounds {other["rounds"].mean():.2f}')
    report = {'args': vars(args), 'config': model.config, 'parameters': sum(p.numel() for p in model.parameters()), 'train_seconds': seconds, 'history': history, 'rows': [], 'thresholds': {}}
    report['work'] = [{'split': split, 'cell': name, **{key: float(x.mean()) for key, x in own.items()}, 'read_most': float(own['read'].max())} for (split, name), own in numbers.items()]
    names = list(splits['fresh'])
    grouped = [(hosted['fresh', name], V.scene_groups(hosted['fresh', name], max(len(splits['test'][name].names), 1) if name in splits['test'] else 1)) for name in names]
    log('tier | threshold | split | cell | correct area: mean | worst 5% | listed / faces | precision | recall | faces a view: listed | visible')
    for tier in V.TIERS:
        th = V.threshold_by_scenes(grouped, tier)
        key = f'{tier[0]:.2f}/{tier[1]:.2f}'
        if th is None:
            log(f'tier {key}: not met on the fresh scenes even with every read face listed')
            continue
        report['thresholds'][key] = th
        for (split, name), views in hosted.items():
            m = V.metrics(views, th)
            report['rows'].append({'tier': key, 'split': split, 'cell': name, **m})
            log(f'{key} | {th:.4f} | {split} | {name} | {m["correct_area_mean"]:.4f} | {m["correct_area_worst5_mean"]:.4f} | {m["listed_over_candidates"]:.3f} | {m["precision"]:.3f} | {m["recall"]:.3f} | {m["listed_faces_mean"]:.1f} | {m["visible_faces_mean"]:.1f}')
    # A diagnosis, not the acceptance: each cell alone, its thresholds chosen on its own fresh scenes by the same groups.
    log('by cell alone (a diagnosis): tier | cell | threshold | fresh: correct area mean | worst 5% | test: mean | worst 5% | faces a view listed (test)')
    report['cells_alone'] = []
    for name, entry in zip(names, grouped):
        for tier in V.TIERS:
            key = f'{tier[0]:.2f}/{tier[1]:.2f}'
            th = V.threshold_by_scenes([entry], tier)
            if th is None:
                log(f'{key} | {name} | not met on its fresh scenes')
                continue
            f = V.metrics(hosted['fresh', name], th)
            t = V.metrics(hosted['test', name], th) if ('test', name) in hosted else None
            report['cells_alone'].append({'tier': key, 'cell': name, 'threshold': th, 'fresh': f, 'test': t})
            log(f'{key} | {name} | {th:.4f} | {f["correct_area_mean"]:.4f} | {f["correct_area_worst5_mean"]:.4f} | ' +
                (f'{t["correct_area_mean"]:.4f} | {t["correct_area_worst5_mean"]:.4f} | {t["listed_faces_mean"]:.1f}' if t else '- | - | -'))
    log('the scores on what was read: threshold | split | cell | of the visible area read, listed: mean | worst 5% | faces a view: listed | read | visible | precision')
    report['read_rows'] = []
    for th in READ_THRESHOLDS:
        for (split, name), views in hosted.items():
            kept, listed, read, visible, hit = [], 0, 0, 0, 0
            for h in views:
                got, on = h['p'] >= 0, h['p'] >= th
                total = h['area'][got].sum()
                if total > 0:
                    kept.append(h['area'][on].sum() / total)
                listed, read, visible, hit = listed + int(on.sum()), read + int(got.sum()), visible + int(h['y'].sum()), hit + int((on & h['y']).sum())
            c = np.sort(np.array(kept)) if kept else np.ones(1)
            n = max(len(views), 1)
            row = {'threshold': th, 'split': split, 'cell': name, 'kept_mean': float(c.mean()), 'kept_worst5_mean': float(c[:max(1, math.ceil(0.05 * len(c)))].mean()),
                   'listed_faces_mean': listed / n, 'read_faces_mean': read / n, 'visible_faces_mean': visible / n, 'precision': hit / max(listed, 1)}
            report['read_rows'].append(row)
            log(f'{th:g} | {split} | {name} | {row["kept_mean"]:.4f} | {row["kept_worst5_mean"]:.4f} | {row["listed_faces_mean"]:.1f} | {row["read_faces_mean"]:.1f} | {row["visible_faces_mean"]:.1f} | {row["precision"]:.3f}')
    return report


SCORED = ('directory', 'view', 'scene', 'cell', 'kind', 'found', 'correct', 'read', 'rounds', 'score')


def score_views(model, dirs, args, device):
    """Every view of the directories' cells answered (the likeliest decisions unless --drawn): by view where it is
    (the directory and its index in the directory's views), its scene, cell and kind, the share of its visible area
    read, K73's correct area at --threshold (-1 without one), the share of the triangles read, its rounds and its
    score. A directory at a time."""
    rows = []
    for directory in dirs:
        for name, cell in cells_of([directory], 'score', args.cells.split(','), device).items():
            p, own = evaluate(model, cell, args, device)
            correct = V.correct_areas(hosts_of(cell, np.arange(cell.views), p), args.threshold) if args.threshold is not None else np.full(cell.views, -1.0)
            for k in range(cell.views):
                rows.append((directory, int(cell.source_view[k]), cell.names[int(cell.scene_host[k])], name, POSES[int(cell.kind_host[k])],
                             float(own['found'][k]), float(correct[k]), float(own['read'][k]), int(own['rounds'][k]), float(own['score'][k])))
            log(f'{directory} | {name} | {cell.views} views | visible area read {own["found"].mean():.4f}' + (f' | correct area {correct.mean():.4f}' if args.threshold is not None else '') +
                f' | triangles read {own["read"].mean():.4f} | rounds {own["rounds"].mean():.2f}')
            del cell
            release(device, args)
    return rows


def missed(r):
    """A scored view's hardness: the visible area it missed, by K73's correct area when there is one, else by what
    it read."""
    return 1.0 - (r[6] if r[6] >= 0 else r[5])


def hardest(rows, n):
    """The n hardest views (`missed`), the earlier first among equals."""
    m = np.array([missed(r) for r in rows])
    return [rows[k] for k in np.argsort(-m, kind='stable')[:n]]


def by_scene(rows, n, kinds):
    """Of each scene at most n views: first of each kind of `kinds` its hardest, n // (len(kinds) + 1) of them, then
    the hardest of the scene's other views up to n; in the rows' order."""
    scenes = {}
    for k, r in enumerate(rows):
        scenes.setdefault((r[0], r[2]), []).append(k)
    kept = set()
    for at in scenes.values():
        own = [at[j] for j in np.argsort(-np.array([missed(rows[k]) for k in at]), kind='stable')]
        taken = []
        for word in kinds:
            taken += [k for k in own if rows[k][4] == word][:n // (len(kinds) + 1)]
        taken += [k for k in own if k not in taken][:n - len(taken)]
        kept.update(taken)
    return [rows[k] for k in sorted(kept)]


def write_rows(path, rows):
    with open(path, 'w', encoding='utf-8', newline='\n') as f:
        f.write('\t'.join(SCORED) + '\n')
        f.write(''.join('\t'.join(f'{x:.6f}' if isinstance(x, float) else str(x) for x in r) + '\n' for r in rows))


def read_pool(path):
    """A pool's views by directory, as `cells_of` keeps them."""
    keep = {}
    with open(path, encoding='utf-8') as f:
        head = f.readline().rstrip('\n').split('\t')
        at, view = head.index('directory'), head.index('view')
        for line in f:
            p = line.rstrip('\n').split('\t')
            keep.setdefault(p[at], []).append(int(p[view]))
    return {d: np.array(sorted(v), dtype=np.int64) for d, v in keep.items()}


def scoring(args, device):
    """--score: a model answers the views of some directories; with --pool, the hardest of them are the pool."""
    saved = torch.load(args.load, map_location=device)
    model = make_model(saved['config']).to(device)
    model.load_state_dict(saved['state'])
    log(f'{args.load}: decisions {"drawn" if args.drawn else "the likeliest"}')
    t0 = time.time()
    rows = score_views(model, args.score.split(','), args, device)
    write_rows(os.path.join(args.out, 'scored.tsv'), rows)
    found = np.array([r[5] for r in rows])
    log(f'{len(rows)} views in {time.time() - t0:.0f} s; visible area read {found.mean():.4f}' + (f'; correct area {np.mean([r[6] for r in rows]):.4f} at {args.threshold:g}' if args.threshold is not None else ''))
    if args.pool or args.pool_scene:
        kinds = [k for k in args.pool_kinds.split(',') if k]
        pool = by_scene(rows, args.pool_scene, kinds) if args.pool_scene else rows
        pool = hardest(pool, args.pool) if args.pool else pool
        write_rows(os.path.join(args.out, 'pool.tsv'), pool)
        hard = np.array([missed(r) for r in rows])
        edge = min(missed(r) for r in pool)
        log(f'the pool: {len(pool)} views' + (f', at most {args.pool_scene} a scene ({", ".join(kinds) or "no kind"} first)' if args.pool_scene else '') +
            f'; they missed at least {edge:.6f} of their visible area ({int((hard >= edge).sum())} views missed at least that); visible area read in the pool {np.mean([r[5] for r in pool]):.4f}' +
            (f', correct area {np.mean([r[6] for r in pool]):.4f}' if args.threshold is not None else ''))
        for name in args.cells.split(','):
            mine = [r for r in rows if r[3] == name]
            if mine:
                held = [r for r in pool if r[3] == name]
                kinds = ', '.join(f'{word} {sum(r[4] == word for r in held)} of {sum(r[4] == word for r in mine)}' for word in POSES if any(r[4] == word for r in mine))
                log(f'    {name}: {len(held)} of {len(mine)} views; by kind {kinds}')


# The Numbers of the model as the window's inference takes them (`export`): each one's scale (the rest of it, its count
# and waves and frequencies, is in its weights).
NUMBERS = ('camera_numbers', 'box_numbers', 'count_numbers', 'corner_numbers', 'place_numbers', 'order_numbers', 'note_corners', 'note_place', 'note_order')
# The threshold the window starts at when the model has no tier (docs/mimari/okuyan-model-cikarim.md "1.").
WINDOW_THRESHOLD = 0.01


def exporting(args, device):
    """--export (T3.4r2, K123; docs/mimari/okuyan-model-cikarim.md): the model of --load for the window's inference
    in WGSL, and its answers to some test views for the parity. In the out dir: the weights as one flat f4 array
    (`weights.npy`) with each tensor's name, shape and offset (`weights.txt`, in the order of the state, as
    `visibility.py --export` writes them); the model's build, the cap of its reads, the coordinates' unit, the scales of
    its Numbers and the threshold the window starts at (`reader.txt`); its tiers' thresholds (`thresholds.txt`, the
    report's: none if no tier held); the scenes it was trained by (`plan.txt`); and the parity: of every
    `--export-views`-th view of each scene of the --test directories in --cells, each decision the likeliest (K121), the
    view (`parity.tsv`: directory, view, cell, scene, last pass), the triangles it read with the round after which each
    was read (`parity_born.npy`, pairs) and the score logit of each face read (`parity_face.npy`, `parity_logit.npy`),
    by view from the offsets (`parity_reads.npy`, `parity_faces.npy`)."""
    saved = torch.load(args.load, map_location=device)
    if saved['config'].get('levels'):
        import levels
        model = make_model(saved['config']).to(device)
        model.load_state_dict(saved['state'])
        levels.export(model, args, device)
        return
    model = Reader(**saved['config']).to(device)
    model.load_state_dict(saved['state'])
    model.eval()
    if model.fine or model.see_layers:
        raise SystemExit('the window reads a note of one level, without the layers that see (fine 0, see 0)')
    if model.attention == 'linear' or model.summaries % 64:
        raise SystemExit("the window's shaders take the full attention and summaries by 64s (T3.4s2)")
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
    build = [f'width {c["width"]}', f'heads {c["heads"]}', f'layers {c["layers"]}', f'ff {c["ff"]}', f'run {c["run"]}', f'piece {c["piece"]}', f'steps {c["steps"]}',
             f'near {",".join(str(k) for k in c["near"])}', f'cap {args.cap!r}', f'unit {float(model.unit)!r}', f'threshold {WINDOW_THRESHOLD!r}',
             f'attention {model.attention}', f'summaries {model.summaries}', f'camera {int(model.camera_key)}']
    build += [f'scale {name} {getattr(model, name).scale!r}' for name in NUMBERS]
    with open(os.path.join(out, 'reader.txt'), 'w', encoding='utf-8', newline='\n') as f:
        f.write('\n'.join(build) + '\n')
    # The tiers and the scenes of the training: the report beside the model, if it is there.
    report = os.path.join(os.path.dirname(args.load), 'report.json')
    trained = json.load(open(report, encoding='utf-8')) if os.path.isfile(report) else None
    with open(os.path.join(out, 'thresholds.txt'), 'w', encoding='utf-8', newline='\n') as f:
        if trained:
            f.write(''.join(f'{key.replace("/", " ")} {th!r}\n' for key, th in trained['thresholds'].items()))
    if trained:
        ra = trained['args']
        dirs = [('train', d) for d in ra['train'].split(',')]
        if ra.get('hard'):
            dirs += [('train', d) for d in read_pool(ra['hard'])]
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
    # The parity: the views answered one at a time, each decision the likeliest.
    rows, born, faces, logits, reads, counts = [], [], [], [], [0], [0]
    t0 = time.time()
    for directory in (args.test.split(',') if args.test else []):
        for name, cell in cells_of([directory], 'test', args.cells.split(','), device).items():
            for s in range(len(cell.names)):
                views = np.nonzero(cell.scene_host == s)[0][::args.export_views]
                for v in views:
                    with torch.no_grad():
                        ep = model.episode(cell, torch.tensor([v], dtype=torch.long, device=device), args.cap)
                    b = ep['born'][0].cpu().numpy()
                    t = np.nonzero(b)[0]
                    born.append(np.stack([t, b[t]], 1).astype('<i4'))
                    logit = ep['face_logit'][0].cpu().numpy()
                    f = np.nonzero(logit > -np.inf)[0]
                    faces.append(f.astype('<i4'))
                    logits.append(logit[f].astype('<f4'))
                    reads.append(reads[-1] + len(t))
                    counts.append(counts[-1] + len(f))
                    rows.append((directory, int(cell.source_view[v]), name, cell.names[s], int(ep['last'][0])))
            log(f'parity: {directory} {name}: {sum(r[2] == name and r[0] == directory for r in rows)} views')
    with open(os.path.join(out, 'parity.tsv'), 'w', encoding='utf-8', newline='\n') as f:
        f.write('directory\tview\tcell\tscene\tlast\n')
        f.write(''.join('\t'.join(str(x) for x in r) + '\n' for r in rows))
    np.save(os.path.join(out, 'parity_born.npy'), np.concatenate(born) if born else np.zeros((0, 2), dtype='<i4'))
    np.save(os.path.join(out, 'parity_face.npy'), np.concatenate(faces) if faces else np.zeros(0, dtype='<i4'))
    np.save(os.path.join(out, 'parity_logit.npy'), np.concatenate(logits) if logits else np.zeros(0, dtype='<f4'))
    np.save(os.path.join(out, 'parity_reads.npy'), np.array(reads, dtype='<i8'))
    np.save(os.path.join(out, 'parity_faces.npy'), np.array(counts, dtype='<i8'))
    log(f'exported {args.load} to {out}: {at} weights, {len(rows)} parity views in {time.time() - t0:.0f} s')


def main():
    warnings.filterwarnings('ignore', message='Converting mask without torch.bool')
    ap = argparse.ArgumentParser()
    ap.add_argument('out')
    ap.add_argument('--train', help="the training scenes' array directories, with commas")
    ap.add_argument('--fresh', help='the fresh scenes that choose the thresholds')
    ap.add_argument('--test')
    ap.add_argument('--cells', default='city100,clutter')
    ap.add_argument('--epochs', type=int, default=20)
    ap.add_argument('--seed', type=int, default=1)
    ap.add_argument('--batch', type=int, default=16)
    ap.add_argument('--pairs', type=int, default=32_000_000, help="a pass's attention pairs at most (views x records squared)")
    ap.add_argument('--memory', type=float, default=0.0, help="the share of the card's memory the run may hold at most, for a card that is shared (0: no limit)")
    ap.add_argument('--lr', type=float, default=5e-4)
    ap.add_argument('--clip', type=float, default=1.0)
    ap.add_argument('--width', type=int, default=128)
    ap.add_argument('--heads', type=int, default=4)
    ap.add_argument('--layers', type=int, default=2)
    ap.add_argument('--ff', type=int, default=256)
    ap.add_argument('--run', type=int, default=16, help="the triangles of the array a vector of the scene's note is written from (in two levels, the fine vectors a coarse one is)")
    ap.add_argument('--fine', type=int, default=0, help='the note in two levels (T3.4r4): the triangles a fine vector is written from (0: one level)')
    ap.add_argument('--see', type=int, default=0, help='layers that see after the reading, over the camera and the read faces (T3.4r3; 0: none)')
    ap.add_argument('--attention', default='full', choices=ATTENTIONS, help="the trunk's attention (T3.4s): every row to every row, through summaries, or linear")
    ap.add_argument('--summaries', type=int, default=0, help='with --attention summary, the summary vectors of a layer')
    ap.add_argument('--camera', action='store_true', help="with --attention summary, the rows look at the camera's row beside the summaries")
    ap.add_argument('--init', help="a model whose parts of the same name and size start the new one; the writer's runs and the requests are new (with --fine)")
    ap.add_argument('--piece', type=int, default=32, help="the width of a triangle's vector in the writer")
    ap.add_argument('--steps', type=int, default=4, help='the reads of a query at most')
    ap.add_argument('--near', default='2,8', help='the triangles a read face may ask for next to it in the array, after or before')
    ap.add_argument('--cap', type=float, default=0.75, help="the share of a scene's triangles a query may read at most")
    ap.add_argument('--work', type=float, default=0.0, help="the work term's weight in the score")
    ap.add_argument('--work-rise', type=int, default=0, help='the epochs through which the work weight rises from 0 to --work (0: it is --work from the first)')
    ap.add_argument('--compute', type=float, default=0.5, help='the weight of the passes beside the triangles read in the work')
    ap.add_argument('--miss', type=float, default=0.01, help='the score a visible face not read counts as given')
    ap.add_argument('--visible-norm', action='store_true', help="the accuracy term's visible faces divided by the view's visible weight, not the scene's whole (T3.4s)")
    ap.add_argument('--policy', type=float, default=1.0)
    ap.add_argument('--ask', type=float, default=1.0, help="the weight of the notes' requests in the decisions' loss")
    ap.add_argument('--stop', type=float, default=1.0, help="the weight of the decision to stop in the decisions' loss")
    ap.add_argument('--explore', type=float, default=0.25, help='the share of the training views that go on past a decision to stop')
    ap.add_argument('--value', type=float, default=0.5)
    ap.add_argument('--entropy', type=float, default=0.01)
    ap.add_argument('--views', type=int, default=0, help="the views of each cell an epoch shows (0: all)")
    ap.add_argument('--train-sample', type=int, default=1200, help="the training views of each cell the report scores")
    ap.add_argument('--drawn', action='store_true', help='the report draws each decision as the training does, in place of taking the likeliest (K121)')
    ap.add_argument('--load', help='a model to go on from, or with --epochs 0 to report on')
    ap.add_argument('--score', help="directories whose every view the model of --load answers, with commas: by view the visible area it read (scored.tsv)")
    ap.add_argument('--pool', type=int, default=0, help='with --score, the views that missed the most of their visible area, as the hard pool (pool.tsv)')
    ap.add_argument('--pool-scene', type=int, default=0, help='with --score, at most this many views of each scene in the pool')
    ap.add_argument('--pool-kinds', default='', help='with --pool-scene, kinds of view whose hardest take a share of each scene first, with commas')
    ap.add_argument('--threshold', type=float, help="with --score, the threshold of K73's correct area by which a view's hardness is measured (else by the area it read)")
    ap.add_argument('--train-cells', help='the cells whose views the training shows, beside the hard pool (default: --cells)')
    ap.add_argument('--hard', help='a hard pool (pool.tsv) the training draws from (K119)')
    ap.add_argument('--hard-share', type=float, default=0.6, help="the share of an epoch's views drawn from the hard pool")
    ap.add_argument('--export', action='store_true', help="write the model of --load for the window's inference here, with its answers to the views of --test for the parity (T3.4r2)")
    ap.add_argument('--export-views', type=int, default=10, help="with --export, every n-th view of each test scene in --cells goes to the parity")
    ap.add_argument('--levels', action='store_true', help='the reading model of many levels (T3.4t2; levels.py): the scene in its reading order, the note in levels')
    ap.add_argument('--cap-rows', type=int, default=16384, help='with --levels, the triangles a view reads at most')
    ap.add_argument('--work-floor', type=float, default=128.0, help="with --levels, the least of the visible triangles a view's work is divided by")
    ap.add_argument('--extra', type=int, default=2, help='with --levels, the rounds past the levels')
    ap.add_argument('--no-deep', action='store_true', help="with --levels, the training's groups are the standard ones (no deep note)")
    ap.add_argument('--no-stop', action='store_true', help='with --levels (or a model of many levels loaded), no decision to stop: a view ends when it opens and reads nothing new')
    args = ap.parse_args()
    os.makedirs(args.out, exist_ok=True)
    device = torch.device('cuda' if torch.cuda.is_available() else 'cpu')
    torch.manual_seed(args.seed)
    if args.memory and device.type == 'cuda':
        torch.cuda.set_per_process_memory_fraction(args.memory, torch.cuda.current_device())
    if args.export:
        if not args.load:
            ap.error('--export writes the model of --load')
        exporting(args, device)
        return
    if args.score:
        if not args.load:
            ap.error('--score answers with the model of --load')
        scoring(args, device)
        return
    if not (args.train and args.fresh and args.test):
        ap.error('a training or a report takes --train, --fresh and --test')
    if not 0.0 <= args.hard_share < 1.0:
        ap.error('--hard-share is a share below 1')
    wanted = args.cells.split(',')
    own = args.train_cells.split(',') if args.train_cells else wanted
    splits = {split: cells_of(dirs.split(','), split, cells, device) for split, dirs, cells in (('train', args.train, own), ('fresh', args.fresh, wanted), ('test', args.test, wanted))}
    if args.hard:
        pool = read_pool(args.hard)
        splits['hard'] = cells_of(list(pool), 'hard', wanted, device, keep=pool)
    for split, cells in splits.items():
        for name, c in cells.items():
            log(f'{split} | {name}: {len(c.names)} scenes, {c.views} views, triangles at most {c.triangles_most}, faces at most {c.faces_most}')
    if args.load:
        saved = torch.load(args.load, map_location=device)
        config = saved['config']
        if config.get('levels') and args.no_stop:
            # A model of many levels made to go on without its decision to stop (T3.4t2).
            config = {**config, 'stops': False}
        model = make_model(config).to(device)
        model.load_state_dict(saved['state'])
    elif args.levels:
        import levels
        model = levels.Levels(args.width, args.heads, args.layers, args.ff, 16, 16, args.piece, args.extra, tuple(int(a) for a in args.near.split(',')), args.attention,
                              args.summaries, args.camera, not args.no_deep, not args.no_stop).to(device)
        if args.init:
            # The trunk and the heads of the same name and size start as the given model's; the encoders and the writer
            # are new (their inputs are others).
            got = torch.load(args.init, map_location=device)
            own = model.state_dict()
            taken = {k: v for k, v in got['state'].items() if k in own and own[k].shape == v.shape and k.split('.')[0] in ('trunk', 'ask', 'follow', 'stop', 'value', 'score')}
            model.load_state_dict(taken, strict=False)
            new = sorted({k.split('.')[0] for k in own if k not in taken})
            log(f'{len(taken)} of {len(own)} tensors from {args.init}; new: {", ".join(new)}')
    else:
        model = Reader(args.width, args.heads, args.layers, args.ff, args.run, args.piece, args.steps, tuple(int(a) for a in args.near.split(',')), args.fine, args.see,
                       args.attention, args.summaries, args.camera).to(device)
        if args.init:
            # The parts the two models share start as the given model's. Between one level and two the writer's run
            # layer (`note`, whose input differs in meaning) and the requests (`ask`) start new. Between forms of the
            # attention the rows' attention, norms and feed-forward are taken (named alike), the summaries are new.
            got = torch.load(args.init, map_location=device)
            saved, before = got['state'], got['config']
            own = model.state_dict()
            fresh = ('note.', 'ask.') if before.get('fine', 0) != args.fine else ()
            taken = {k: v for k, v in saved.items() if k in own and own[k].shape == v.shape and not k.startswith(fresh)}
            model.load_state_dict(taken, strict=False)
            new = sorted({'.'.join(p for p in k.split('.')[:4] if not p.isdigit()) for k in own if k not in taken})
            log(f'{len(taken)} of {len(own)} tensors from {args.init} ({before.get("attention", "full")} attention); new: {", ".join(new) or "none"}')
        else:
            corners = torch.cat([c.tri[k, :int(n)].reshape(-1) for c in splits['train'].values() for k, n in enumerate(c.triangles)])
            model.unit.fill_(float(corners.std()))
    if getattr(model, 'levels', False):
        # The deep note of the training (okuyan-model-olcek.md "3.5"): the groups drawn anew each batch.
        model.shapes = np.random.default_rng([args.seed, 0x6465])
        log(f'{sum(p.numel() for p in model.parameters())} parameters; the reading model of many levels (cap {args.cap_rows} triangles, work over the visible triangles, at least {args.work_floor:g})')
    else:
        log(f'{sum(p.numel() for p in model.parameters())} parameters; the coordinates\' unit {float(model.unit):.5f}')
    history, seconds = train(model, splits['train'], args, device, hard=splits.get('hard')) if args.epochs else ([], 0.0)
    report = report_of(model, splits, args, device, history, seconds)
    with open(os.path.join(args.out, 'report.json'), 'w', encoding='utf-8', newline='\n') as f:
        json.dump(report, f, indent=1)
    with open(os.path.join(args.out, 'thresholds.txt'), 'w', encoding='utf-8', newline='\n') as f:
        f.write(''.join(f'{key.replace("/", " ")} {th!r}\n' for key, th in report['thresholds'].items()))
    log(f'training {seconds:.0f} s')


if __name__ == '__main__':
    main()
