"""The first visibility model (T3.4b; docs/mimari/model.md "2."): for a view of a scene, the faces it sees (path A).

The training data are the arrays of `tetra-viewer --export-training` (docs/mimari/model.md "1."): the scenes' faces
and triangles, and for each view its camera and visible faces with the share of the screen each covers. Only the
scene and the visible faces are read (K67): a face a view does not list is hidden.

A view's candidates are the faces turned towards the eye that reach the frustum: the box on the screen of each of their
triangles clipped at a near plane meets the screen (a conservative filter: every visible face seen from outside its
object is one). With --two-sided (K80) a face turned away is one too: where bodies cross, the envelope's slit shows
the inside of a face. With --open (T3.4j, K96) a face turned away is one only if its object is open (`face_open`, the
core's word on a shell with a gap): to an eye outside the objects a closed surface shows no face from behind. The
model scores each candidate from its features in the camera's frame; a set transformer lets
the candidates of a view see one another. The list is the candidates scored at or above a threshold; drawing the
list with the depth test is outside the model (K73).

Accuracy is that of K73 for A: the visible area of the listed faces over the visible area of the view (a face left
out is a hole or shows what is behind it; an extra face is hidden by the depth test). The list's size over the
candidates and its precision are reported beside it: an extra face costs no accuracy, only time and memory.

A model scores its own training scenes more surely than unseen ones, so with --folds k the thresholds are chosen on
the training scenes scored out of fold (K78): the scenes of each kind fall into k folds by their seed, a model trained
on the other folds scores each fold, and the model trained on every training scene is evaluated at those thresholds.
The greatest threshold at which the pooled views meet a tier meets it on unseen scenes about half the time; with
--groups it is the greatest at which the tier holds in 95% of the groups of training scenes as many as the test
scenes of their kind (K79), so that a test of that size meets it with a margin.

With --objects it is the stream's model (T3.4f, K84; docs/mimari/akis-modeli.md): a view's candidates are the objects
whose triangles clipped at the near plane have a box on the screen that meets it, labelled by the visible area of
their faces, and the model gives each two numbers: whether it is seen, and the logarithm of its visible area if so.
The accuracy is the same, the listed objects' visible area over the view's; the loader's priority is the expected
visible area.

With --local (K88 for the object model, K90 for the face model) a candidate attends only to itself and to the
candidates whose boxes on the screen meet its: which of them hides it the model learns.

With --session (T3.4j; K87, K91, K96, K97; docs/mimari/oturumlu-egitim.md) the data is a session's: its training
scenes (<data dir>/train), its fresh ones (<data dir>/fresh), which choose the thresholds in place of the folds, and
the fixed test (--test <dir>). --resume <model.pt> goes on from a model and keeps its feature scales. --hard <dir>
weighs the views by what a scorer that never saw them missed (its lists as `tetra-viewer --infer --dump` writes them,
its first-tier threshold with --hard-threshold): a view comes up more often in an epoch the more visible area the
scorer missed, a hidden candidate the scorer listed weighs more in the loss; each cell of a kind and size keeps its
share of the epoch's pairs, so an epoch takes as long. --budget <s> warns when the training runs past it or is going to
(K97); it never stops the training.

Usage: python tools/train/visibility.py <data dir> <out dir> [--epochs n] [--seed n] [--pairs] [--two-sided] [--open]
       [--objects] [--folds k] [--groups] [--bucket] [--layers n] [--no-attention] [--local] [--local-margin m] [--max-pairs n]
       [--load <model.pt>] [--export <dir>] [--session] [--test <dir>] [--resume <model.pt>] [--hard <dir>]
       [--hard-threshold x] [--budget s]
"""

import argparse
import itertools
import warnings
import json
import math
import os
import time

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

FEATURES = 18
# The features of an object candidate (--objects; `objects_of`).
OBJECT_FEATURES = 14
EPS = 1e-6
# The visible areas the object model's second number learns are taken at this share of the screen at least: far below
# a pixel of any screen (1920 x 1080 is 4.8e-7), so that the logarithm is bounded, not a resolution.
AREA_FLOOR = 1e-12
# The weight of the object model's area against its visibility in the loss.
AREA_WEIGHT = 0.25
# The near plane the faces are clipped at for their boxes on the screen (display units): far below any eye's gap.
NEAR = 1e-7
# The tiers of K59 and K73: the mean accuracy of the views and the mean of their worst 5% at least.
TIERS = ((0.90, 0.75), (0.95, 0.85), (0.99, 0.95))
# PyTorch's cached memory is given back once it holds more than this share of the card's (`release`).
CACHE_SHARE = 0.6
# The share of the groups of scenes that must meet a tier with --groups (K79).
GROUP_SHARE = 0.95


def load(directory):
    """The arrays of a split by name (the file name without .npy)."""
    return {f[:-4]: np.load(os.path.join(directory, f)) for f in sorted(os.listdir(directory)) if f.endswith('.npy')}


def host_scene(arrays):
    """What the queries on the GPU are given of the scenes and views, made as the viewer makes it (`infer.rs`:
    `SceneFaces::new`, `Camera::of`) so that both sides start from the same f32 numbers (K95): each face's area and
    area-weighted centroid, summed in f64 triangle by triangle in their order; each view's frame (right, up, look), made
    orthonormal in f64, the tangent of half its angle and that times the aspect. Every step is a basic IEEE operation in
    the viewer's order (numpy on the CPU; the tangent by the C library, as the viewer's)."""
    tri = arrays['triangles'].astype(np.float64)
    ft = arrays['face_triangles']
    faces = len(ft) - 1
    face_of_tri = np.repeat(np.arange(faces), np.diff(ft))
    pa, pb, pc = tri[:, 0], tri[:, 1], tri[:, 2]
    u, v = pb - pa, pc - pa
    cr = np.stack([u[:, 1] * v[:, 2] - u[:, 2] * v[:, 1], u[:, 2] * v[:, 0] - u[:, 0] * v[:, 2], u[:, 0] * v[:, 1] - u[:, 1] * v[:, 0]], 1)
    w = 0.5 * np.sqrt(cr[:, 0] * cr[:, 0] + cr[:, 1] * cr[:, 1] + cr[:, 2] * cr[:, 2])
    area = np.zeros(faces)
    centroid = np.zeros((faces, 3))
    # np.add.at adds one triangle after another, in their order: the viewer's loop.
    np.add.at(area, face_of_tri, w)
    np.add.at(centroid, face_of_tri, (pa + pb + pc) / 3.0 * w[:, None])
    centroid = centroid / np.maximum(area, 1e-30)[:, None]
    cam = arrays['view_camera'].astype(np.float64)

    def unit(x):
        return x / np.maximum(np.sqrt(x[:, 0] * x[:, 0] + x[:, 1] * x[:, 1] + x[:, 2] * x[:, 2]), 1e-12)[:, None]

    def cross(x, y):
        return np.stack([x[:, 1] * y[:, 2] - x[:, 2] * y[:, 1], x[:, 2] * y[:, 0] - x[:, 0] * y[:, 2], x[:, 0] * y[:, 1] - x[:, 1] * y[:, 0]], 1)

    look = unit(cam[:, 3:6])
    right = unit(cross(look, cam[:, 6:9]))
    up = cross(right, look)
    tan = np.array([math.tan(x / 2.0) for x in cam[:, 9]]).astype(np.float32)
    aspect = arrays['view_camera'][:, 10].astype(np.float32)
    return {
        'area': area.astype(np.float32), 'centroid': centroid.astype(np.float32),
        'eye': arrays['view_camera'][:, 0:3].astype(np.float32), 'right': right.astype(np.float32), 'up': up.astype(np.float32), 'look': look.astype(np.float32),
        'tv': tan, 'tu': tan * aspect,
    }


def fma(a, b, c):
    """a b + c rounded once to float32, as the GPU's fused multiply-add: the product of two float32 is exact in
    float64, and the sum is rounded there before it is rounded to float32 (the two roundings give another bit than the
    one only where the sum falls within 2^-29 of the middle of two float32)."""
    return (a.double() * b.double() + c.double()).float()


def recip(b):
    """1 / b for b > 0 as the GPU's query computes it for the boxes on the screen (K95), within a unit or two of the
    last place: b is f 2^e with f in [0.5, 1); a line through f starts the reciprocal of f (2.8125 - 1.875 f, a
    sixteenth off at most) and three Newton steps r + r (1 - f r) follow, each two fused multiply-adds; the power of
    two comes back at the end. A GPU's own division is not rounded the same everywhere (the measurement machine's
    gave another last bit than IEEE division in a quarter of the corners); these operations are."""
    f, e = torch.frexp(b)
    r = fma(torch.full_like(f, -1.875), f, torch.full_like(f, 2.8125))
    one = torch.ones_like(f)
    for _ in range(3):
        r = fma(r, fma(-f, r, one), r)
    return torch.ldexp(r, -e)


def dot3(a, b):
    """The inner product of two triples as the shader's `dot3` sums it (K95): fma(a.z, b.z, fma(a.x, b.x, a.y b.y)).
    The measurement machine's shader compiler fuses a product and a sum whatever way the sum is written; the shader
    writes the fused order out and this is it."""
    return fma(a[..., 2], b[..., 2], fma(a[..., 0], b[..., 0], a[..., 1] * b[..., 1]))


def views_of(arrays, device, two_sided=False, open_limited=False, chunk=64, every_face=False):
    """Each view's candidates: their features, whether they are visible, their visible area; and the visible faces the
    filter dropped (it drops none if it is exact). Computed a scene and `chunk` views at a time on the device. The
    filter: the faces turned towards the eye; with `two_sided` every face; with `open_limited` also the faces of open
    objects (`face_open`). With `every_face` (T3.4p, K110) there is no filter: every face of the scene is a candidate,
    and `filter` says which of them the filter would have kept.

    The candidates and the features are computed in float32 by the operations of the GPU's query, in its order
    (`FEATURES_WGSL` of infer.rs; K95): the boxes on the screen decide which candidates a local attention lets attend
    to one another, and a box computed another way differs in its last bits."""
    sf, ft = arrays['scene_faces'], arrays['face_triangles']
    host = {k: torch.tensor(v, device=device) for k, v in host_scene(arrays).items()}
    tri = torch.tensor(arrays['triangles'], dtype=torch.float32, device=device)
    normal = torch.tensor(arrays['face_normal'], dtype=torch.float32, device=device)
    face_of_tri = torch.repeat_interleave(torch.arange(len(ft) - 1, device=device), torch.tensor(np.diff(ft), device=device))
    vv, vf, va = arrays['view_visible'], arrays['visible_face'], arrays['visible_area']
    out = []
    dropped = {'faces': 0, 'area': 0.0, 'visible': 0, 'visible_area': 0.0}
    if open_limited and 'face_open' not in arrays:
        raise SystemExit('--open: the arrays do not say which objects are open (face_open.npy; tetra-viewer of T3.4j writes it)')
    face_open = torch.tensor(arrays['face_open'], device=device) > 0 if open_limited else None
    near, eps, big = torch.tensor(NEAR, dtype=torch.float32, device=device), torch.tensor(EPS, dtype=torch.float32, device=device), 3.0e38
    for s in range(len(sf) - 1):
        scene_views = np.nonzero(arrays['view_scene'] == s)[0]
        if len(scene_views) == 0:
            continue
        f0, f1 = int(sf[s]), int(sf[s + 1])
        t0, t1 = int(ft[f0]), int(ft[f1])
        P = tri[t0:t1]                                     # T x 3 x 3
        tf = (face_of_tri[t0:t1] - f0)                     # T
        nf = f1 - f0
        face_object = torch.tensor(arrays['face_object'][f0:f1], device=device)
        for c0 in range(0, len(scene_views), chunk):
            views = scene_views[c0:c0 + chunk]
            V = len(views)
            vi = torch.as_tensor(views, device=device)
            eye, right, up, look = (host[k][vi] for k in ('eye', 'right', 'up', 'look'))
            tu, tv = host['tu'][vi][:, None, None], host['tv'][vi][:, None, None]
            d = P[None] - eye[:, None, None, :]                # V x T x 3 x 3
            x = dot3(d, right[:, None, None, :])
            y = dot3(d, up[:, None, None, :])
            z = dot3(d, look[:, None, None, :])                # V x T x 3
            idx = tf[None, :, None].expand(V, -1, 3).reshape(V, -1)
            front_z = z > near
            one = torch.ones_like(z)
            # A corner in front of the near plane, on the screen.
            zs = torch.where(front_z, z, one)
            pu = x * recip(zs * tu)
            pv = y * recip(zs * tv)
            # Where the triangle's edges (0 1, 1 2, 2 0) cross the near plane: with the corners in front of it, the
            # corners of the triangle clipped at it, whose box on the screen is exact.
            xb, yb, zb = x.roll(-1, 2), y.roll(-1, 2), z.roll(-1, 2)
            crossing = (z - near) * (zb - near) < 0
            t = ((near - z).abs() * recip(torch.where(crossing, (zb - z).abs(), one))).clamp(0.0, 1.0)
            eu = fma(t, xb - x, x) * recip(near * tu)
            ev = fma(t, yb - y, y) * recip(near * tv)

            def reduce(src, how, fill, index=idx):
                r = torch.full((V, nf), fill, dtype=src.dtype, device=device)
                return r.scatter_reduce(1, index, src.reshape(V, -1), reduce=how, include_self=True)

            idx6 = tf[None, :, None].expand(V, -1, 6).reshape(V, -1)
            ok = torch.cat([front_z, crossing], -1)
            cu, cv = torch.cat([pu, eu], -1), torch.cat([pv, ev], -1)
            any_front = reduce(front_z.float(), 'amax', 0.0) > 0
            any_behind = reduce((~front_z).float(), 'amax', 0.0) > 0
            u_min = reduce(torch.where(ok, cu, torch.full_like(cu, big)), 'amin', big, idx6)
            u_max = reduce(torch.where(ok, cu, torch.full_like(cu, -big)), 'amax', -big, idx6)
            v_min = reduce(torch.where(ok, cv, torch.full_like(cv, big)), 'amin', big, idx6)
            v_max = reduce(torch.where(ok, cv, torch.full_like(cv, -big)), 'amax', -big, idx6)
            z_min = reduce(z, 'amin', big)
            z_max = reduce(z, 'amax', -big)
            straddle = any_front & any_behind
            c = host['centroid'][f0:f1][None] - eye[:, None, :]    # V x F x 3
            n = normal[f0:f1][None].expand(V, -1, -1)
            facing = -dot3(n, c)                                   # n . (eye - c)
            dist = torch.maximum(torch.sqrt(dot3(c, c)), eps)
            on_screen = (u_min <= 1) & (u_max >= -1) & (v_min <= 1) & (v_max >= -1)
            turned = (facing > 0) | two_sided
            if open_limited:
                turned = turned | face_open[f0:f1][None]
            candidate = turned & any_front & on_screen
            kept = candidate
            if every_face:
                candidate = torch.ones_like(candidate)
            box = torch.stack([u_min, u_max, v_min, v_max], -1).clamp(-1.0, 1.0)
            area = host['area'][f0:f1][None]
            feats = torch.stack([
                dot3(c, right[:, None, :]) / dist,
                dot3(c, up[:, None, :]) / dist,
                dot3(c, look[:, None, :]) / dist,
                torch.log(dist),
                dot3(n, right[:, None, :]),
                dot3(n, up[:, None, :]),
                dot3(n, look[:, None, :]),
                facing / dist,
                torch.log(area.clamp_min(1e-30) / (dist * dist)),
                box[..., 0], box[..., 1], box[..., 2], box[..., 3],
                torch.log(torch.maximum(z_min, eps)),
                torch.log(torch.maximum(z_max, eps)),
                straddle.float(),
                torch.log(facing.abs().clamp_min(1e-9)),
                (box[..., 1] - box[..., 0]) * (box[..., 3] - box[..., 2]) / 4.0,
            ], -1)
            assert feats.shape[-1] == FEATURES and feats.dtype == torch.float32
            for k, view in enumerate(views):
                seen = torch.tensor(vf[vv[view]:vv[view + 1]] - f0, dtype=torch.long, device=device)
                area_seen = torch.tensor(va[vv[view]:vv[view + 1]], dtype=torch.float32, device=device)
                label = torch.zeros(nf, device=device)
                label[seen] = 1.0
                seen_area = torch.zeros(nf, device=device)
                seen_area[seen] = area_seen
                cand = candidate[k]
                missed = (label > 0) & ~cand
                dropped['faces'] += int(missed.sum())
                dropped['area'] += float(seen_area[missed].sum())
                dropped['visible'] += int(len(seen))
                dropped['visible_area'] += float(area_seen.sum())
                keep = cand.nonzero().squeeze(1)
                out.append({
                    'scene': s,
                    'view': int(view),
                    'face': keep + f0,
                    'x': feats[k][keep],
                    'y': label[keep],
                    'area': seen_area[keep],
                    'total_area': float(area_seen.sum()),
                    'object': face_object[keep],
                })
                if every_face:
                    out[-1]['filter'] = kept[k][keep]
    return out, dropped


def objects_of(arrays, device, chunk=64):
    """Each view's object candidates (--objects; docs/mimari/akis-modeli.md "2."): their features, whether they are
    visible, their visible area (the sum of their visible faces'); and the visible objects the filter dropped. An
    object is a candidate if a corner of its triangles is in front of the near plane and the box on the screen of its
    triangles clipped at that plane meets the screen: a conservative filter (an object seen has a triangle on the
    screen), with no test of the faces' facing. Computed a scene and `chunk` views at a time on the device.

    The features, in the camera's frame: the direction of the object's centroid (its triangles' area-weighted) and the
    logarithm of its distance; the logarithm of its surface area over the distance squared; the logarithm of the solid
    angle of its faces turned towards the eye, Σ area · cos / distance² over them (each from its centroid); the
    clipped box (±1) and its share of the screen; the logarithms of the nearest and farthest depth of its corners;
    whether the eye's plane crosses it."""
    sf, ft, fo = arrays['scene_faces'], arrays['face_triangles'], arrays['face_object']
    tri_all = torch.tensor(arrays['triangles'], dtype=torch.float64, device=device)
    normal_all = torch.tensor(arrays['face_normal'], dtype=torch.float64, device=device)
    camera_all = torch.tensor(arrays['view_camera'], dtype=torch.float64, device=device)
    vv, vf, va = arrays['view_visible'], arrays['visible_face'], arrays['visible_area']
    out = []
    dropped = {'faces': 0, 'area': 0.0, 'visible': 0, 'visible_area': 0.0}
    for s in range(len(sf) - 1):
        views = np.nonzero(arrays['view_scene'] == s)[0]
        if len(views) == 0:
            continue
        f0, f1 = int(sf[s]), int(sf[s + 1])
        t0, t1 = int(ft[f0]), int(ft[f1])
        P = tri_all[t0:t1]                                 # T x 3 x 3
        face_obj = torch.tensor(fo[f0:f1], dtype=torch.long, device=device)
        no = int(fo[f0:f1].max()) + 1
        tf = torch.repeat_interleave(torch.arange(f1 - f0, device=device), torch.tensor(np.diff(ft[f0:f1 + 1]), device=device))
        to = face_obj[tf]                                  # the object of each triangle
        cr = torch.cross(P[:, 1] - P[:, 0], P[:, 2] - P[:, 0], dim=1)
        tri_area = 0.5 * cr.norm(dim=1)
        face_area = torch.zeros(f1 - f0, dtype=torch.float64, device=device).index_add_(0, tf, tri_area)
        face_c = torch.zeros(f1 - f0, 3, dtype=torch.float64, device=device).index_add_(0, tf, P.mean(dim=1) * tri_area[:, None])
        face_c = face_c / face_area.clamp_min(1e-30)[:, None]
        obj_area = torch.zeros(no, dtype=torch.float64, device=device).index_add_(0, to, tri_area)
        obj_c = torch.zeros(no, 3, dtype=torch.float64, device=device).index_add_(0, to, P.mean(dim=1) * tri_area[:, None])
        obj_c = obj_c / obj_area.clamp_min(1e-30)[:, None]
        normal = normal_all[f0:f1]
        for c0 in range(0, len(views), chunk):
            vs = views[c0:c0 + chunk]
            cam = camera_all[vs]
            eye, look, up = cam[:, 0:3], F.normalize(cam[:, 3:6], dim=1), cam[:, 6:9]
            right = F.normalize(torch.cross(look, up, dim=1), dim=1)
            up = torch.cross(right, look, dim=1)
            tan = torch.tan(cam[:, 9] / 2)
            aspect = cam[:, 10]
            d = P[None] - eye[:, None, None, :]            # V x T x 3 x 3
            x = (d * right[:, None, None, :]).sum(-1)
            y = (d * up[:, None, None, :]).sum(-1)
            z = (d * look[:, None, None, :]).sum(-1)       # V x T x 3
            V = len(vs)
            idx = to[None, :, None].expand(V, -1, 3).reshape(V, -1)
            front_z = z > NEAR
            tz = tan[:, None, None]
            u = torch.where(front_z, x / (z.clamp_min(NEAR) * tz * aspect[:, None, None]), torch.zeros_like(z))
            v = torch.where(front_z, y / (z.clamp_min(NEAR) * tz), torch.zeros_like(z))
            # As for the faces (`views_of`): the corners of the triangles clipped at the near plane.
            xb, yb, zb = x.roll(-1, 2), y.roll(-1, 2), z.roll(-1, 2)
            crossing = (z - NEAR) * (zb - NEAR) < 0
            t = ((NEAR - z) / torch.where(crossing, zb - z, torch.ones_like(z))).clamp(0.0, 1.0)
            ue = (x + t * (xb - x)) / (NEAR * tz * aspect[:, None, None])
            ve = (y + t * (yb - y)) / (NEAR * tz)
            idx6 = to[None, :, None].expand(V, -1, 6).reshape(V, -1)

            def reduce(src, how, fill, index=None):
                r = torch.full((V, no), fill, dtype=src.dtype, device=device)
                return r.scatter_reduce(1, idx if index is None else index, src.reshape(V, -1), reduce=how, include_self=True)

            inf = float('inf')
            ok = torch.cat([front_z, crossing], -1)
            pu, pv = torch.cat([u, ue], -1), torch.cat([v, ve], -1)
            any_front = reduce(front_z.double(), 'amax', 0.0) > 0
            any_behind = reduce((~front_z).double(), 'amax', 0.0) > 0
            u_min = reduce(torch.where(ok, pu, torch.full_like(pu, inf)), 'amin', inf, idx6)
            u_max = reduce(torch.where(ok, pu, torch.full_like(pu, -inf)), 'amax', -inf, idx6)
            v_min = reduce(torch.where(ok, pv, torch.full_like(pv, inf)), 'amin', inf, idx6)
            v_max = reduce(torch.where(ok, pv, torch.full_like(pv, -inf)), 'amax', -inf, idx6)
            z_min = reduce(z, 'amin', inf)
            z_max = reduce(z, 'amax', -inf)
            straddle = any_front & any_behind
            on_screen = (u_min <= 1) & (u_max >= -1) & (v_min <= 1) & (v_max >= -1)
            candidate = any_front & on_screen
            # The solid angle of the faces turned towards the eye, each from its centroid.
            fc = face_c[None] - eye[:, None, :]            # V x F x 3
            fd = fc.norm(dim=-1).clamp_min(EPS)
            facing = -(normal[None] * fc).sum(-1)          # n . (eye - c)
            solid = torch.where(facing > 0, face_area[None] * facing / fd ** 3, torch.zeros_like(facing))
            solid = torch.zeros(V, no, dtype=torch.float64, device=device).index_add_(1, face_obj, solid)
            c = obj_c[None] - eye[:, None, :]              # V x O x 3
            dist = c.norm(dim=-1).clamp_min(EPS)
            cc = torch.stack([(c * right[:, None]).sum(-1), (c * up[:, None]).sum(-1), (c * look[:, None]).sum(-1)], -1)
            box = torch.stack([u_min, u_max, v_min, v_max], -1).clamp(-1.0, 1.0)
            feats = torch.cat([
                cc / dist[..., None],
                torch.log(dist)[..., None],
                torch.log(obj_area[None].clamp_min(1e-30) / dist ** 2)[..., None],
                torch.log(solid.clamp_min(1e-12))[..., None],
                box,
                ((box[..., 1] - box[..., 0]) * (box[..., 3] - box[..., 2]) / 4)[..., None],
                torch.log(z_min.clamp_min(EPS))[..., None],
                torch.log(z_max.clamp_min(EPS))[..., None],
                straddle.double()[..., None],
            ], -1).float()
            assert feats.shape[-1] == OBJECT_FEATURES
            for k, view in enumerate(vs):
                seen_faces = torch.tensor(vf[vv[view]:vv[view + 1]] - f0, dtype=torch.long, device=device)
                area = torch.tensor(va[vv[view]:vv[view + 1]], dtype=torch.float64, device=device)
                seen_area = torch.zeros(no, dtype=torch.float64, device=device).index_add_(0, face_obj[seen_faces], area)
                label = (seen_area > 0).float()
                cand = candidate[k]
                missed = (label > 0) & ~cand
                dropped['faces'] += int(missed.sum())
                dropped['area'] += float(seen_area[missed].sum())
                dropped['visible'] += int(label.sum())
                dropped['visible_area'] += float(area.sum())
                keep = cand.nonzero().squeeze(1)
                out.append({
                    'scene': s,
                    'view': int(view),
                    'face': keep,
                    'x': feats[k][keep],
                    'y': label[keep],
                    'area': seen_area[keep].float(),
                    'total_area': float(area.sum()),
                    'object': keep,
                })
    return out, dropped


PAIRS = 5


def pair_features(x):
    """For each pair (i, j) of a view's candidates, from their raw features: the share of i's box on the screen that
    j's box covers and the other way round, and j's nearest and farthest depth against i's nearest (logarithms): what
    an occluder of i looks like."""
    box, near, far = x[..., 9:13], x[..., 13], x[..., 14]
    u0, u1, v0, v1 = box.unbind(-1)
    w = (torch.minimum(u1[:, :, None], u1[:, None, :]) - torch.maximum(u0[:, :, None], u0[:, None, :])).clamp_min(0)
    h = (torch.minimum(v1[:, :, None], v1[:, None, :]) - torch.maximum(v0[:, :, None], v0[:, None, :])).clamp_min(0)
    area = ((u1 - u0) * (v1 - v0)).clamp_min(1e-8)
    inter = w * h
    return torch.stack([inter / area[:, :, None], inter / area[:, None, :], near[:, None, :] - near[:, :, None],
                        far[:, None, :] - near[:, :, None], (inter > 0).float()], -1)


class Layer(nn.Module):
    """A pre-norm encoder layer whose attention takes an additive bias for each pair and head."""

    def __init__(self, d, heads, ff):
        super().__init__()
        self.heads = heads
        self.norm1, self.norm2 = nn.LayerNorm(d), nn.LayerNorm(d)
        self.qkv, self.out = nn.Linear(d, 3 * d), nn.Linear(d, d)
        self.ff = nn.Sequential(nn.Linear(d, ff), nn.ReLU(), nn.Linear(ff, d))

    def forward(self, h, bias, pad):
        B, N, D = h.shape
        q, k, v = self.qkv(self.norm1(h)).view(B, N, 3, self.heads, D // self.heads).permute(2, 0, 3, 1, 4)
        logits = q @ k.transpose(-1, -2) / math.sqrt(D // self.heads) + bias
        logits = logits.masked_fill(pad[:, None, None, :], float('-inf'))
        a = torch.softmax(logits, dim=-1) @ v
        h = h + self.out(a.transpose(1, 2).reshape(B, N, D))
        return h + self.ff(self.norm2(h))


def model_of(state, objects, pairs=False):
    """The model whose weights a state holds, its layers, attention and neighbourhood read from the names of its
    tensors (T3.4g1, T3.4g5)."""
    blocks = {k.split('.')[1] for k in state if k.startswith('blocks.')}
    encoder = {k.split('.')[2] for k in state if k.startswith('encoder.layers.')} | {k.split('.')[1] for k in state if k.startswith('layers.')}
    if blocks or not encoder:
        return Model(objects=objects, pairs=pairs, layers=len(blocks) // 2, attention=False)
    margin = float(state['local_margin'][0]) if 'local_margin' in state else None
    return Model(objects=objects, pairs=pairs, layers=len(encoder), local='local_attention' in state, margin=margin)


# Where a candidate's box on the screen (u0, u1, v0, v1) is among its raw features: a face's (`views_of`) and an
# object's (`objects_of`).
FACE_BOX, OBJECT_BOX = 9, 6


def local_mask(x, pad, heads, box=OBJECT_BOX, margin=None):
    """K88: the pairs of a view's candidates that may not attend (True), for each head: a candidate attends to itself
    and to the candidates whose boxes on the screen (raw features box to box + 3) meet its, in front or behind; never
    to the padding. The face model's (K90) and the object model's alike. With a margin (K93) the boxes meet when they
    overlap by more than it on both axes: boxes that touch at a shared edge, whose overlap rounding decides, never
    attend. Without one (the models before K93) they meet with a positive area."""
    u0, u1, v0, v1 = x[..., box:box + 4].unbind(-1)
    if margin is None:
        meet = (u0[:, :, None] < u1[:, None, :]) & (u0[:, None, :] < u1[:, :, None]) & (v0[:, :, None] < v1[:, None, :]) & (v0[:, None, :] < v1[:, :, None])
    else:
        across = torch.minimum(u1[:, :, None], u1[:, None, :]) - torch.maximum(u0[:, :, None], u0[:, None, :])
        down = torch.minimum(v1[:, :, None], v1[:, None, :]) - torch.maximum(v0[:, :, None], v0[:, None, :])
        meet = (across > margin) & (down > margin)
    meet &= ~pad[:, None, :]
    meet |= torch.eye(x.shape[1], dtype=torch.bool, device=x.device)[None]
    return (~meet).repeat_interleave(heads, dim=0)


class Block(nn.Module):
    """A pre-norm residual feed-forward block over each candidate alone (T3.4g1): a layer's attention, or its
    feed-forward part, in a model without attention."""

    def __init__(self, d, ff):
        super().__init__()
        self.norm = nn.LayerNorm(d)
        self.ff = nn.Sequential(nn.Linear(d, ff), nn.ReLU(), nn.Linear(ff, d))

    def forward(self, h):
        return h + self.ff(self.norm(h))


class Model(nn.Module):
    """A set transformer over a view's candidates: an embedding, pre-norm encoder layers, a score per candidate. With
    `pairs`, each layer's attention takes a bias from the pair's geometry (`pair_features`). The object model
    (`objects`) has two outputs a candidate: the logit of its being seen and its standardized log visible area (the
    mean and deviation of the training's visible areas' logarithms in `area_mean`, `area_std`).

    Without `attention` (T3.4g1) no candidate sees another: each layer is two feed-forward blocks (`Block`), the first
    in place of the attention with about its parameters; with no layers the head reads the embedding. With `local`
    (K88, T3.4g5; the face model's K90, T3.4h) a candidate attends only to those whose boxes on the screen meet its
    (`local_mask`); the buffer `local_attention` marks it in the weights, and `local_margin` the overlap a pair needs
    (K93; none in the models before it)."""

    def __init__(self, d=64, heads=4, layers=3, ff=128, pairs=False, objects=False, attention=True, local=False, margin=None):
        super().__init__()
        self.pairs = pairs
        self.objects = objects
        self.attention = attention and layers > 0
        self.local = local
        self.heads = heads
        if local and not (self.attention and not pairs):
            raise ValueError('a local attention is a model\'s with attention and without the pair bias (K88, K90)')
        if local:
            self.register_buffer('local_attention', torch.ones(1))
            if margin is not None:
                self.register_buffer('local_margin', torch.full((1,), float(margin)))
        self.margin = margin if local else None
        features = OBJECT_FEATURES if objects else FEATURES
        self.embed = nn.Sequential(nn.Linear(features, d), nn.ReLU(), nn.Linear(d, d))
        if not self.attention:
            self.blocks = nn.ModuleList(Block(d, ff) for _ in range(2 * layers))
        elif pairs:
            self.layers = nn.ModuleList(Layer(d, heads, ff) for _ in range(layers))
            self.bias = nn.Sequential(nn.Linear(PAIRS, 16), nn.ReLU(), nn.Linear(16, heads * layers))
            self.heads = heads
        else:
            layer = nn.TransformerEncoderLayer(d, heads, ff, dropout=0.0, activation='relu', batch_first=True, norm_first=True)
            self.encoder = nn.TransformerEncoder(layer, layers, enable_nested_tensor=False)
        self.head = nn.Sequential(nn.LayerNorm(d), nn.Linear(d, 2 if objects else 1))
        self.register_buffer('mean', torch.zeros(features))
        self.register_buffer('std', torch.ones(features))
        if objects:
            self.register_buffer('area_mean', torch.zeros(1))
            self.register_buffer('area_std', torch.ones(1))

    def forward(self, x, pad):
        """The logits (B x N), or for the object model the logits and standardized log areas (B x N x 2)."""
        h = self.embed((x - self.mean) / self.std)
        if not self.attention:
            for block in self.blocks:
                h = block(h)
            out = self.head(h)
            return out if self.objects else out.squeeze(-1)
        if self.local:
            out = self.head(self.encoder(h, mask=local_mask(x, pad, self.heads, OBJECT_BOX if self.objects else FACE_BOX, self.margin)))
            return out if self.objects else out.squeeze(-1)
        if self.objects:
            return self.head(self.encoder(h, src_key_padding_mask=pad))
        if not self.pairs:
            return self.head(self.encoder(h, src_key_padding_mask=pad)).squeeze(-1)
        B, N, _ = x.shape
        bias = self.bias(pair_features(x)).view(B, N, N, len(self.layers), self.heads).permute(3, 0, 4, 1, 2)
        for layer, b in zip(self.layers, bias):
            h = layer(h, b, pad)
        return self.head(h).squeeze(-1)


def batch(views, device):
    n = max(len(v['y']) for v in views)
    x = torch.zeros(len(views), max(n, 1), views[0]['x'].shape[-1], device=device)
    y = torch.zeros(len(views), max(n, 1), device=device)
    area = torch.zeros(len(views), max(n, 1), device=device)
    pad = torch.ones(len(views), max(n, 1), dtype=torch.bool, device=device)
    for i, v in enumerate(views):
        k = len(v['y'])
        x[i, :k], y[i, :k], area[i, :k], pad[i, :k] = v['x'], v['y'], v['area'], False
    return x, y, area, pad


def hard_of(views, device):
    """The scorer's mark of a batch's candidates (`mark_hard`): 1 for a hidden candidate the scorer listed, padded as
    `batch` pads; None if no view is marked."""
    if not any('hard' in v for v in views):
        return None
    n = max(max(len(v['y']) for v in views), 1)
    hard = torch.zeros(len(views), n, device=device)
    for i, v in enumerate(views):
        if 'hard' in v:
            hard[i, :len(v['y'])] = v['hard']
    return hard


def loss_weights(y, area, hard, hidden):
    """The weight of each candidate in the loss: a visible face 2 + 100 times its share of the screen (a missed one
    leaves a hole, the larger the worse; K59 "5."), a hidden one 1, or `hidden` if the scorer listed it (K96)."""
    one = torch.ones_like(y) if hard is None else 1.0 + (hidden - 1.0) * hard
    return torch.where(y > 0, 2.0 + 100.0 * area, one)


def mark_hard(views, directory, threshold, device):
    """K96: what a scorer that never saw the views made of them, from its lists (`tetra-viewer --infer <split> <export>
    --all --dump <directory>`: each view's candidates as faces of the split, and their scores). Each view gets
    `difficulty`, the share of its visible area the scorer's list at `threshold` leaves out (0 for a view that sees
    nothing), and `hard`, 1 for each of its hidden candidates the scorer listed. The scorer's candidates hold the
    views': a face the scorer does not have is not listed."""
    index = np.load(os.path.join(directory, 'view_index.npy'))
    first = np.load(os.path.join(directory, 'view_candidates.npy'))
    face = torch.tensor(np.load(os.path.join(directory, 'candidate_face.npy')), dtype=torch.long, device=device)
    score = torch.tensor(np.load(os.path.join(directory, 'scores.npy')), device=device)
    at = {int(v): k for k, v in enumerate(index)}
    missing = 0
    for v in views:
        k = at.get(v['view'])
        if k is None:
            missing += 1
            v['difficulty'], v['hard'] = 0.0, torch.zeros_like(v['y'])
            continue
        a, b = int(first[k]), int(first[k + 1])
        listed = face[a:b][score[a:b] >= threshold]
        on = torch.isin(v['face'], listed)
        seen = v['y'] > 0
        v['hard'] = (on & ~seen).float()
        v['difficulty'] = 1.0 - float(v['area'][on & seen].sum()) / v['total_area'] if v['total_area'] > 0 else 0.0
    return missing


def epoch_copies(views, cells, power, most):
    """K96: how often each view comes up in an epoch. A view's weight is 1 + (most - 1) difficulty^power, at most
    `most` times that of a view the scorer had right. Within each cell (`cells`: a view's kind and size) the weights
    are scaled so that the cell's pairs in the epoch (a view's candidates squared, times its copies) stay those of an
    epoch that shows every view once: the hard views do not take the epoch from the other cells, and it takes as
    long."""
    weight = np.array([1.0 + (most - 1.0) * max(v.get('difficulty', 0.0), 0.0) ** power for v in views])
    pairs = np.array([float(len(v['y'])) ** 2 for v in views])
    copies = np.zeros(len(views))
    for cell in sorted(set(cells)):
        own = np.array([c == cell for c in cells])
        copies[own] = weight[own] * pairs[own].sum() / max((weight[own] * pairs[own]).sum(), 1e-30)
    return copies


def release(device):
    """Gives PyTorch's cached memory back once it holds more than `CACHE_SHARE` of the card's. A large view leaves
    blocks of its own sizes in the cache and a larger one's do not fit them: the cache grows past the card's memory
    though little of it is in use (2.6 GB in use against 13.6 GB held in a session's largest cell). Windows then pages
    the card's memory into the system's instead of failing, and an epoch takes four times its time (T3.4j2)."""
    if device.type == 'cuda' and torch.cuda.memory_reserved(device) > CACHE_SHARE * torch.cuda.get_device_properties(device).total_memory:
        torch.cuda.empty_cache()


def pieces_of(views, budget):
    """A batch cut, in its order, into pieces whose padded pairs (views x candidates squared) stay within `budget`; a
    view past it alone is a piece. No budget: the batch whole."""
    if not budget:
        return [views]
    pieces, piece, most = [], [], 0
    for v in views:
        n = len(v['y'])
        if piece and (len(piece) + 1) * max(most, n) ** 2 > budget:
            pieces.append(piece)
            piece, most = [], 0
        piece.append(v)
        most = max(most, n)
    return pieces + [piece]


def scores(model, views, device, size=32, areas=False, max_pairs=0):
    """Each view's scores (the chance that a candidate is seen); with `areas`, for the object model, also its raw
    second output (the standardized log visible area). With `max_pairs` the views are scored by their size, in batches
    of at most that many padded pairs (views x candidates squared; a view past it alone): a session's views run from
    tens of candidates to thousands (T3.4j)."""
    out, raw = [None] * len(views), [None] * len(views)
    order = list(range(len(views)))
    if max_pairs:
        order.sort(key=lambda i: len(views[i]['y']))
    model.eval()
    with torch.no_grad():
        i = 0
        while i < len(order):
            j = i + 1
            if max_pairs:
                while j < len(order) and j - i < size and (j - i + 1) * len(views[order[j]]['y']) ** 2 <= max_pairs:
                    j += 1
            else:
                j = min(i + size, len(order))
            part = [views[k] for k in order[i:j]]
            x, _, _, pad = batch(part, device)
            o = model(x, pad)
            p = torch.sigmoid(o[..., 0] if model.objects else o)
            for row, k in enumerate(order[i:j]):
                n = len(views[k]['y'])
                out[k] = p[row, :n].clone()
                if areas:
                    raw[k] = o[row, :n, 1].clone()
            del x, pad, o, p
            release(device)
            i = j
    return (out, raw) if areas else out


def epoch_pairs(sizes, batch, max_pairs, bucket):
    """The padded pairs of an epoch that shows views of these candidate counts once (K97's measure of its time): the
    batches by size if `bucket`, else in the order given; each cut into pieces of `max_pairs` as `pieces_of` cuts."""
    sizes = sorted(int(n) for n in sizes) if bucket else [int(n) for n in sizes]
    total = 0
    for i in range(0, len(sizes), batch):
        piece, most = 0, 0
        for n in sizes[i:i + batch]:
            if max_pairs and piece and (piece + 1) * max(most, n) ** 2 > max_pairs:
                total += piece * most ** 2
                piece, most = 0, 0
            piece += 1
            most = max(most, n)
        total += piece * most ** 2
    return total


def expected_areas(model, probs, raw):
    """The object model's expected visible area of each candidate, the loader's priority: the chance that it is seen
    times its visible area if so."""
    m, s = float(model.area_mean), float(model.area_std)
    return [p * torch.exp(m + s * r) for p, r in zip(probs, raw)]


def host(views, probs):
    """The views' labels, visible areas, objects and scores as numpy arrays, for the metrics."""
    return [{'y': v['y'].cpu().numpy() > 0, 'area': v['area'].cpu().numpy().astype(np.float64), 'object': v['object'].cpu().numpy(),
             'total': v['total_area'], 'p': p.cpu().numpy(), 'scene': v['scene']} for v, p in zip(views, probs)]


def priority_report(model, splits, kinds, device):
    """How well the object model orders a view's candidates for the loader (docs/mimari/akis-modeli.md "5."): by
    split and kind, the share of the view's visible area that the first k candidates cover, k the view's visible
    objects, when they are taken by the expected area, by the score alone and by the score times the box's share of the
    screen (feature 10; the face model's best weight in T3.4d was alike); and the median error of the area's logarithm
    (natural) over the visible candidates."""
    rows = []
    print('priority: split | kind | visible area in the first k (k the visible objects) by: expected area | score | score x box | median |ln area error|')
    for split, views in splits.items():
        probs, raw = scores(model, views, device, areas=True)
        expected = expected_areas(model, probs, raw)
        m, s = float(model.area_mean), float(model.area_std)
        for kind in sorted(set(kinds[split])):
            shares, errors = {'expected': [], 'score': [], 'box': []}, []
            for v, p, r, e, k in zip(views, probs, raw, expected, kinds[split]):
                if k != kind or v['total_area'] <= 0:
                    continue
                y, area = v['y'].cpu().numpy() > 0, v['area'].cpu().numpy().astype(np.float64)
                n = int(y.sum())
                keys = {'expected': e.cpu().numpy(), 'score': p.cpu().numpy(), 'box': (p * v['x'][:, 10]).cpu().numpy()}
                for name, key in keys.items():
                    first = np.argsort(-key, kind='stable')[:n]
                    shares[name].append(area[first].sum() / v['total_area'])
                if n:
                    predicted = (m + s * r.cpu().numpy())[y]
                    errors.extend(np.abs(predicted - np.log(np.maximum(area[y], AREA_FLOOR))))
            row = {'split': split, 'kind': kind, **{n: float(np.mean(x)) for n, x in shares.items()}, 'log_area_error_median': float(np.median(errors)) if errors else float('nan')}
            rows.append(row)
            print(f"priority: {split} | {kind} | {row['expected']:.4f} | {row['score']:.4f} | {row['box']:.4f} | {row['log_area_error_median']:.3f}")
    return rows


def correct_areas(views, threshold):
    """K73's accuracy for A of each view: the visible area of the listed faces over the view's visible area."""
    return np.array([h['area'][h['p'] >= threshold].sum() / h['total'] if h['total'] > 0 else 1.0 for h in views])


def metrics(views, threshold):
    """K73's accuracy for A by view, and the list's size, precision and recall, faces and objects."""
    listed = cands = tp = vis = obj_listed = obj_vis = obj_tp = 0
    for h in views:
        keep = h['p'] >= threshold
        listed += int(keep.sum())
        cands += len(keep)
        tp += int((keep & h['y']).sum())
        vis += int(h['y'].sum())
        lo, vo = np.unique(h['object'][keep]), np.unique(h['object'][h['y']])
        obj_listed += len(lo)
        obj_vis += len(vo)
        obj_tp += len(np.intersect1d(lo, vo, assume_unique=True))
    c = np.sort(correct_areas(views, threshold))
    worst = c[:max(1, int(math.ceil(0.05 * len(c))))]
    n = max(len(views), 1)
    return {
        'threshold': float(threshold),
        'correct_area_mean': float(c.mean()),
        'correct_area_worst5_mean': float(worst.mean()),
        'listed_over_candidates': listed / max(cands, 1),
        'precision': tp / max(listed, 1),
        'recall': tp / max(vis, 1),
        'objects_precision': obj_tp / max(obj_listed, 1),
        'objects_recall': obj_tp / max(obj_vis, 1),
        'listed_faces_mean': listed / n,
        'visible_faces_mean': vis / n,
        'candidates_mean': cands / n,
    }


def worst_views(views, threshold):
    """The worst 5% of views by accuracy: their mean accuracy, the mean the filter allows them, their visible faces,
    candidates and visible area (the share of the screen)."""
    c = correct_areas(views, threshold)
    worst = np.argsort(c, kind='stable')[:max(1, int(math.ceil(0.05 * len(c))))]
    w = [views[i] for i in worst]
    bound = np.array([h['area'].sum() / h['total'] if h['total'] > 0 else 1.0 for h in w])
    return {'mean': float(c[worst].mean()), 'filter_bound': float(bound.mean()), 'visible': float(np.mean([h['y'].sum() for h in w])),
            'candidates': float(np.mean([len(h['y']) for h in w])), 'area': float(np.mean([h['total'] for h in w]))}


def tier_met(c, tier):
    """Whether accuracies meet a tier: their mean and the mean of their worst 5%."""
    c = np.sort(c)
    return c.mean() >= tier[0] and c[:max(1, int(math.ceil(0.05 * len(c))))].mean() >= tier[1]


def meets(views, threshold, tier):
    """Whether the views meet a tier at a threshold."""
    return tier_met(correct_areas(views, threshold), tier)


def scene_groups(views, size):
    """Every group of `size` of the views' scenes, as the indices of their views."""
    by = {}
    for i, h in enumerate(views):
        by.setdefault(h['scene'], []).append(i)
    return [np.array(sum((by[s] for s in c), [])) for c in itertools.combinations(sorted(by), min(size, len(by)))]


def groups_meeting(views, groups, threshold, tier):
    """The share of the groups of scenes whose views meet a tier at a threshold."""
    c = correct_areas(views, threshold)
    return sum(tier_met(c[g], tier) for g in groups) / max(len(groups), 1)


def greatest(ok):
    """The greatest threshold at which `ok` holds. A lower threshold lists more faces, so every view's accuracy grows
    as it falls (0 lists every candidate); None if even 0 does not do."""
    if not ok(0.0):
        return None
    lo, hi = 0.0, 1.0
    for _ in range(30):
        mid = (lo + hi) / 2
        if ok(mid):
            lo = mid
        else:
            hi = mid
    return lo


def threshold_for(groups, tier):
    """The greatest threshold at which every group of views meets the tier."""
    return greatest(lambda th: all(meets(g, th, tier) for g in groups))


def threshold_by_scenes(kinds, tier):
    """K79: the greatest threshold at which, in every kind, the tier holds in GROUP_SHARE of the groups of its scenes
    (`kinds`: each kind's views and the groups of their scenes)."""
    return greatest(lambda th: all(groups_meeting(v, g, th, tier) >= GROUP_SHARE for v, g in kinds))


def train_model(views, args, device, label='', start=None, copies=None, warnings_out=None):
    """A model trained on views, its features scaled by their mean and deviation, and the seconds it took. The seed
    is set first, so the same views give the same initial weights and order. With `start` the training goes on from
    that model and keeps its scales (K87: they freeze in the first session). With `copies` (`epoch_copies`) a view
    comes up that often in an epoch on the mean, in whole copies drawn each epoch. With a budget (`args.budget`,
    seconds) a warning is printed, and kept in `warnings_out`, once the time passed or the end foreseen at an epoch's
    end is past it (K97); the training goes on."""
    torch.manual_seed(args.seed)
    # A view without a candidate has nothing to score: its attention would have no key (NaN).
    keep = [i for i, v in enumerate(views) if len(v['y']) > 0]
    learn = [views[i] for i in keep]
    if copies is not None:
        copies = np.asarray(copies)[keep]
    if start is not None:
        model = start
    else:
        model = Model(pairs=args.pairs, objects=args.objects, layers=args.layers, attention=not args.no_attention, local=args.local, margin=args.local_margin).to(device)
        allx = torch.cat([v['x'] for v in views])
        model.mean.copy_(allx.mean(0))
        model.std.copy_(allx.std(0).clamp_min(1e-3))
        del allx
    if args.objects and start is None:
        # The second output's scale: the logarithms of the visible objects' areas.
        seen = torch.cat([v['area'][v['y'] > 0] for v in views]).double().clamp_min(AREA_FLOOR).log()
        model.area_mean.fill_(float(seen.mean()))
        model.area_std.fill_(float(seen.std().clamp_min(1e-3)))
    opt = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-4)
    rng = np.random.default_rng(args.seed)
    orders = None
    if copies is not None:
        # The views of every epoch, drawn ahead so that the steps are known: a view's whole copies and one more with
        # the chance of the rest.
        draw = np.random.default_rng([args.seed, 0x4a2d])
        orders = []
        for _ in range(args.epochs):
            times = np.floor(copies).astype(np.int64) + (draw.random(len(copies)) < copies - np.floor(copies))
            orders.append(draw.permutation(np.repeat(np.arange(len(learn)), times)))
    steps = args.epochs * math.ceil(len(learn) / args.batch) if orders is None else sum(math.ceil(len(o) / args.batch) for o in orders)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=args.lr, total_steps=max(steps, 1))
    t = time.time()
    sizes = np.array([len(v['y']) for v in learn])
    hidden = getattr(args, 'hard_hidden', 1.0)
    budget = getattr(args, 'budget', 0.0)
    warned = [False, False]
    for epoch in range(args.epochs):
        model.train()
        order = rng.permutation(len(learn)) if orders is None else orders[epoch]
        # A batch is padded to its largest view. With --bucket the views of an epoch are ordered by their candidates
        # (ties in the shuffled order) and cut into batches, and the batches are shuffled: the big city's views of
        # ~1,000 candidates (T3.4f6) no longer pad those of the small scenes.
        batches = [order[i:i + args.batch] for i in range(0, len(order), args.batch)]
        if args.bucket:
            by_size = order[np.argsort(sizes[order], kind='stable')]
            batches = [by_size[i:i + args.batch] for i in range(0, len(by_size), args.batch)]
            batches = [batches[j] for j in rng.permutation(len(batches))]
        total = 0.0
        for part in batches:
            views = [learn[j] for j in part]
            # With --max-pairs a batch whose attention would not fit is run in pieces, their gradients summed before
            # the step: the loss is the batch's sums over the batch's weights, whichever pieces it is computed in.
            pieces = pieces_of(views, args.max_pairs)
            sums = None
            if len(pieces) > 1:
                weighed = [(loss_weights(v['y'], v['area'], v.get('hard'), hidden), v['y'] > 0) for v in views]
                sums = (sum(w.sum() for w, _ in weighed), sum((w * seen).sum() for w, seen in weighed))
            opt.zero_grad()
            step_loss = 0.0
            # The largest piece first: the blocks it leaves in the cache fit the smaller ones after it.
            for piece in reversed(pieces):
                x, y, area, pad = batch(piece, device)
                out = model(x, pad)
                logit = out[..., 0] if args.objects else out
                # A missed visible face leaves a hole: it weighs more, the more of the screen it covers (K59 "5.").
                weight = loss_weights(y, area, hard_of(piece, device), hidden) * (~pad)
                loss = (F.binary_cross_entropy_with_logits(logit, y, reduction='none') * weight).sum() / (weight.sum() if sums is None else sums[0])
                if args.objects:
                    # The visible area of a visible object, as a logarithm, weighed as its visibility is: an error on a
                    # large object misorders the loader more.
                    target = (area.clamp_min(AREA_FLOOR).log() - model.area_mean) / model.area_std
                    seen = weight * (y > 0)
                    loss = loss + AREA_WEIGHT * (seen * (out[..., 1] - target) ** 2).sum() / (seen.sum() if sums is None else sums[1]).clamp_min(1e-9)
                loss.backward()
                step_loss += float(loss)
                del out, logit, loss
                del x, y, area, pad, weight
                release(device)
            opt.step()
            sched.step()
            total += step_loss * len(part)

        passed = time.time() - t
        if epoch % 5 == 4 or epoch == args.epochs - 1 or budget:
            print(f'{label}epoch {epoch + 1}: loss {total / max(len(order), 1):.4f}, {passed:.0f} s')
        if budget:
            # K97: the end foreseen from the epochs so far; a warning once for each of the two, never a stop.
            foreseen = passed / (epoch + 1) * args.epochs
            for k, (over, text) in enumerate(((passed > budget, f'the training has run {passed:.0f} s, past its budget of {budget:.0f} s'), (foreseen > budget and epoch + 1 < args.epochs, f'the training is going to take {foreseen:.0f} s, past its budget of {budget:.0f} s'))):
                if over and not warned[k]:
                    warned[k] = True
                    print(f'{label}WARNING: {text}; it goes on (K97)')
                    if warnings_out is not None:
                        warnings_out.append(f'epoch {epoch + 1}: {text}')
    return model, time.time() - t


def plan_of(dirs, resume=None):
    """The scenes a model was trained by, a line a scene (`plan.txt`; the window's AI view tells a scene's place in the
    training by it): the split (train, fresh or test), then the scene's name and words as its split's `scenes.txt` has
    them (up to `objects`). A model that goes on from another keeps that one's training and fresh scenes, before its
    own (K87): the plan beside the weights it resumed from."""
    lines, seen = [], set()

    def add(split, words):
        if words[0] not in seen:
            seen.add(words[0])
            lines.append(' '.join([split] + words))

    before = os.path.join(os.path.dirname(resume), 'plan.txt') if resume else None
    if before and os.path.isfile(before):
        for line in open(before, encoding='utf-8'):
            words = line.split()
            if words and words[0] in ('train', 'fresh'):
                add(words[0], words[1:])
    elif before:
        print(f'{before}: the model gone on from names no scenes; the plan has this training\'s only')
    for split, directory in dirs.items():
        for line in open(os.path.join(directory, 'scenes.txt'), encoding='utf-8'):
            words = line.split()
            add(split, words[1:words.index('objects')])
    return lines


def export(model, views, out, thresholds, device, candidates, max_pairs=0, plan=None, precision='f32'):
    """For the inference outside PyTorch (T3.4c): the weights as one flat f4 array (`weights.npy`) with each tensor's
    name, shape and offset (`weights.txt`, in the order of the state), each tier's threshold (`thresholds.txt`), the
    candidates' filter (`candidates.txt`: front, two-sided, open or objects), the scenes of the training (`plan.txt`,
    `plan_of`), how the GPU keeps the weights (`precision.txt`: f32, or half-weights for FP16; T3.4k1), and for the
    parity the views' candidates (faces of the split, or the objects of the view's scene: `candidate_object.npy`), raw
    features and scores; the object model's second output too (`area_scores.npy`)."""
    os.makedirs(out, exist_ok=True)
    with open(os.path.join(out, 'candidates.txt'), 'w', encoding='utf-8', newline='\n') as f:
        f.write(candidates + '\n')
    with open(os.path.join(out, 'precision.txt'), 'w', encoding='utf-8', newline='\n') as f:
        f.write(precision + '\n')
    if plan:
        with open(os.path.join(out, 'plan.txt'), 'w', encoding='utf-8', newline='\n') as f:
            f.write('\n'.join(plan) + '\n')
    flat, lines, at = [], [], 0
    for name, t in model.state_dict().items():
        a = t.detach().cpu().float().numpy().ravel()
        lines.append(f'{name} {"x".join(str(d) for d in t.shape)} {at}')
        flat.append(a)
        at += len(a)
    np.save(os.path.join(out, 'weights.npy'), np.concatenate(flat).astype('<f4'))
    with open(os.path.join(out, 'weights.txt'), 'w', encoding='utf-8', newline='\n') as f:
        f.write('\n'.join(lines) + '\n')
    with open(os.path.join(out, 'thresholds.txt'), 'w', encoding='utf-8', newline='\n') as f:
        f.write(''.join(f'{t[0]:.2f} {t[1]:.2f} {th!r}\n' for t, th in thresholds.items()))
    probs, raw = scores(model, views, device, areas=True) if model.objects else (scores(model, views, device, max_pairs=max_pairs), None)
    counts = np.array([0] + [len(v['y']) for v in views], dtype='<i8').cumsum()
    np.save(os.path.join(out, 'view_candidates.npy'), counts)
    np.save(os.path.join(out, 'view_index.npy'), np.array([v['view'] for v in views], dtype='<i4'))
    name = 'candidate_object.npy' if model.objects else 'candidate_face.npy'
    np.save(os.path.join(out, name), torch.cat([v['face'] for v in views]).cpu().numpy().astype('<i4'))
    np.save(os.path.join(out, 'features.npy'), torch.cat([v['x'] for v in views]).cpu().numpy().astype('<f4'))
    np.save(os.path.join(out, 'scores.npy'), torch.cat(probs).cpu().numpy().astype('<f4'))
    if raw is not None:
        np.save(os.path.join(out, 'area_scores.npy'), torch.cat(raw).cpu().numpy().astype('<f4'))


def main():
    warnings.filterwarnings('ignore', message='Converting mask without torch.bool')
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('data')
    ap.add_argument('out')
    ap.add_argument('--epochs', type=int, default=30)
    ap.add_argument('--seed', type=int, default=1)
    ap.add_argument('--batch', type=int, default=16)
    ap.add_argument('--bucket', action='store_true', help='batch the views of an epoch by their candidates (T3.4f7)')
    ap.add_argument('--lr', type=float, default=None, help='the greatest learning rate of the cycle (default 1e-3, 3e-4 with --resume)')
    ap.add_argument('--load', help='evaluate the weights of this file instead of training')
    ap.add_argument('--half-weights', action='store_true', help='with --load: the learned weights rounded to FP16 (ties to even) and run in f32; the feature scales stay f32 (T3.4k1, K94)')
    ap.add_argument('--pairs', action='store_true', help='bias the attention by the geometry of each pair')
    ap.add_argument('--two-sided', action='store_true', help='faces turned away from the eye are candidates too (K80)')
    ap.add_argument('--open', action='store_true', help='faces turned away are candidates on open objects only (K96; needs face_open.npy)')
    ap.add_argument('--objects', action='store_true', help="the stream's model: the candidates are objects (T3.4f)")
    ap.add_argument('--folds', type=int, default=0, help='choose the thresholds on the training scenes scored out of k folds')
    ap.add_argument('--groups', action='store_true', help="choose them by groups of training scenes as many as the test's (K79)")
    ap.add_argument('--export', help="write the weights, the thresholds and the test views' candidates and scores here")
    ap.add_argument('--layers', type=int, default=3, help='the encoder layers (0: the head reads the embedding)')
    ap.add_argument('--no-attention', action='store_true', help='no candidate sees another: feed-forward blocks in place of the attention (T3.4g1)')
    ap.add_argument('--local', action='store_true', help="a candidate attends only to those whose boxes on the screen meet its (K88, K90)")
    ap.add_argument('--local-margin', type=float, default=None, help='with --local, boxes meet when they overlap by more than this on both axes (K93)')
    ap.add_argument('--max-pairs', type=int, default=0, help='run a batch in pieces of at most this many padded pairs (views x candidates squared), the gradients summed (T3.4h2)')
    ap.add_argument('--session', action='store_true', help="a session's data (T3.4j): train and fresh under the data dir, the thresholds chosen on the fresh scenes by groups")
    ap.add_argument('--test', help="the directory of the test arrays (default <data dir>/test)")
    ap.add_argument('--resume', help='go on from the weights of this file, keeping their feature scales (K87)')
    ap.add_argument('--hard', help="the scorer's lists of the training views (tetra-viewer --infer --all --dump): the hard examples (K96)")
    ap.add_argument('--hard-threshold', type=float, default=None, help="the scorer's first-tier threshold")
    ap.add_argument('--hard-power', type=float, default=0.5, help="a view's weight is 1 + (most - 1) difficulty^power")
    ap.add_argument('--hard-most', type=float, default=4.0, help='the greatest weight of a view against one the scorer had right (K96: 4)')
    ap.add_argument('--hard-hidden', type=float, default=3.0, help='the weight in the loss of a hidden candidate the scorer listed (1: as any hidden one)')
    ap.add_argument('--budget', type=float, default=0.0, help='warn when the training runs past these seconds or is going to (K97)')
    ap.add_argument('--time-pair', type=float, default=4.514e-9, help='seconds a padded pair of an epoch (K97; T3.4h on T3.4a)')
    ap.add_argument('--time-view', type=float, default=4.36e-4, help='seconds a view of an epoch (K97)')
    args = ap.parse_args()
    if args.lr is None:
        args.lr = 3e-4 if args.resume else 1e-3
    if args.hard and args.hard_threshold is None:
        ap.error("--hard takes the scorer's first-tier threshold: --hard-threshold")
    if args.resume and args.load:
        ap.error('--resume trains on from a model, --load evaluates one: take one')
    if args.half_weights and (not args.load or args.objects):
        ap.error("--half-weights rounds a face model's weights it evaluates: it takes --load and not --objects")
    if args.session:
        # A session's views run from tens of candidates to thousands: batches by size, in pieces of a pair budget.
        args.groups, args.bucket, args.max_pairs = True, True, args.max_pairs or 16_000_000
    if args.objects and (args.pairs or args.two_sided or args.open):
        ap.error('--objects takes neither --pairs, --two-sided nor --open: an object is a candidate whichever way its faces turn')
    if args.two_sided and args.open:
        ap.error('--two-sided and --open are two filters: take one')
    if args.pairs and (args.no_attention or args.layers == 0):
        ap.error('--pairs biases the attention: it takes neither --no-attention nor --layers 0')
    if args.local_margin is not None and not args.local:
        ap.error('--local-margin is the local attention\'s: it takes --local')
    if args.local and (args.pairs or args.no_attention or args.layers == 0):
        ap.error('--local limits the attention: it takes neither --pairs, --no-attention nor --layers 0')
    np.random.seed(args.seed)
    device = torch.device('cuda' if torch.cuda.is_available() else 'cpu')
    os.makedirs(args.out, exist_ok=True)
    t = time.time()
    splits, scene_names = {}, {}
    what = 'objects' if args.objects else 'faces'
    dirs = {'train': os.path.join(args.data, 'train')}
    if args.session:
        dirs['fresh'] = os.path.join(args.data, 'fresh')
    dirs['test'] = args.test or os.path.join(args.data, 'test')
    for split, directory in dirs.items():
        arrays = load(directory)
        views, dropped = objects_of(arrays, device) if args.objects else views_of(arrays, device, args.two_sided, args.open)
        splits[split] = views
        scene_names[split] = [line.split()[1] for line in open(os.path.join(directory, 'scenes.txt'), encoding='utf-8')]
        del arrays
        print(f'{split}: {len(views)} views, candidates a view {np.mean([len(v["y"]) for v in views]):.0f}, visible {what} dropped by the filter {dropped["faces"]} of {dropped["visible"]} (area {dropped["area"]:.3g} of {dropped["visible_area"]:.3g})')
    print(f'features {time.time() - t:.1f} s')
    train, test = splits['train'], splits['test']
    kinds = {split: [scene_names[split][v['scene']].split('-')[0] for v in views] for split, views in splits.items()}
    train_time = 0.0
    # K96: the hard examples, from a scorer that never saw the training views.
    copies = None
    if args.hard:
        missing = mark_hard(train, args.hard, args.hard_threshold, device)
        copies = epoch_copies(train, kinds['train'], args.hard_power, args.hard_most)
        print(f'hard examples: the scorer has no list for {missing} of {len(train)} views; a view comes up 1 + {args.hard_most - 1:g} difficulty^{args.hard_power:g} times, scaled within its cell; a hidden candidate the scorer listed weighs {args.hard_hidden:g}')
        print('cell | views | difficulty: mean | 95% | views missing over 1% | over 10% | copies an epoch: least | greatest | views shown an epoch | hidden candidates the scorer listed, a view')
        for cell in sorted(set(kinds['train'])):
            own = [i for i, c in enumerate(kinds['train']) if c == cell]
            d = np.array([train[i]['difficulty'] for i in own])
            c = copies[own]
            marked = np.mean([float(train[i]['hard'].sum()) for i in own])
            print(f'{cell} | {len(own)} | {d.mean():.4f} | {np.quantile(d, 0.95):.4f} | {(d > 0.01).sum()} | {(d > 0.1).sum()} | {c.min():.2f} | {c.max():.2f} | {c.sum():.0f} | {marked:.1f}')
    # K97: the time of the training, foreseen from the pairs of an epoch.
    sizes = [len(v['y']) for v in train if len(v['y']) > 0]
    pairs = epoch_pairs(sizes, args.batch, args.max_pairs, args.bucket)
    shown_views = len(sizes) if copies is None else float(np.sum(copies))
    foreseen = args.epochs * (args.time_pair * pairs + args.time_view * shown_views)
    warnings_out = []
    if not args.load:
        print(f'time: an epoch of {pairs:.4g} padded pairs and {shown_views:.0f} views, {args.time_pair * pairs + args.time_view * shown_views:.0f} s foreseen; {args.epochs} epochs {foreseen:.0f} s' + (f'; budget {args.budget:.0f} s' if args.budget else ''))
        if args.budget and foreseen > args.budget:
            text = f'the training is foreseen to take {foreseen:.0f} s, past its budget of {args.budget:.0f} s'
            print(f'WARNING: {text}; it runs (K97)')
            warnings_out.append(f'before the training: {text}')
    if args.load:
        torch.manual_seed(args.seed)
        # The weights say their architecture: layers, attention, a local neighbourhood and its margin.
        state = torch.load(args.load, map_location=device)
        model = model_of(state, args.objects, args.pairs).to(device)
        model.load_state_dict(state)
        if args.half_weights:
            # T3.4k1: the learned parameters as FP16 keeps them; the buffers (mean, std, local_*) stay f32. FP16
            # widens to f32 exactly, so the GPU that keeps the halves computes the same.
            with torch.no_grad():
                for p in model.parameters():
                    p.copy_(p.half().float())
    else:
        start = None
        if args.resume:
            # The model to go on from says its own architecture; its feature scales stay (K87).
            state = torch.load(args.resume, map_location=device)
            start = model_of(state, args.objects, args.pairs).to(device)
            start.load_state_dict(state)
        model, train_time = train_model(train, args, device, start=start, copies=copies, warnings_out=warnings_out)
        torch.save(model.state_dict(), os.path.join(args.out, 'model.pt'))
        if device.type == 'cuda':
            torch.cuda.empty_cache()
    hosted = {split: host(views, scores(model, views, device, max_pairs=args.max_pairs)) for split, views in splits.items()}
    report = {'epochs': args.epochs, 'seed': args.seed, 'max_pairs': args.max_pairs, 'local_margin': args.local_margin, 'pairs': args.pairs, 'two_sided': args.two_sided, 'open': args.open, 'objects': args.objects, 'layers': args.layers, 'attention': model.attention, 'local': args.local, 'folds': args.folds, 'bucket': args.bucket, 'train_seconds': train_time, 'parameters': sum(p.numel() for p in model.parameters()), 'rows': []}
    report.update({'half_weights': args.half_weights, 'session': args.session, 'resume': args.resume, 'hard': args.hard, 'hard_threshold': args.hard_threshold, 'hard_power': args.hard_power, 'hard_most': args.hard_most, 'hard_hidden': args.hard_hidden, 'lr': args.lr,
                   'pairs_epoch': pairs, 'views_epoch': shown_views, 'foreseen_seconds': foreseen, 'budget_seconds': args.budget, 'warnings': warnings_out})
    if args.objects:
        report['priority'] = priority_report(model, splits, kinds, device)
    # Out of fold: a scene's fold is its seed's remainder; each fold is scored by a model that never saw it.
    choose = 'fresh' if args.session else 'train'
    if args.folds > 1:
        fold = [(int(scene_names['train'][v['scene']].split('-')[1]) - 1) % args.folds for v in train]
        probs = [None] * len(train)
        fold_time = 0.0
        for k in range(args.folds):
            fold_model, seconds = train_model([v for v, f in zip(train, fold) if f != k], args, device, f'fold {k + 1}/{args.folds}: ')
            fold_time += seconds
            held = [i for i, f in enumerate(fold) if f == k]
            for i, p in zip(held, scores(fold_model, [train[i] for i in held], device)):
                probs[i] = p
            del fold_model
            if device.type == 'cuda':
                torch.cuda.empty_cache()
        hosted['oof'] = host(train, probs)
        kinds['oof'] = kinds['train']
        report['fold_seconds'] = fold_time
        choose = 'oof'
        np.save(os.path.join(args.out, 'oof_scores.npy'), torch.cat(probs).cpu().numpy().astype('<f4'))
    shown = [s for s in ('train', 'oof', 'fresh', 'test') if s in hosted]
    # The candidates alone (every one listed): the best the filter allows. Then each tier's threshold, the greatest at
    # which both kinds of the training scenes (scored out of fold with --folds) meet it.
    chosen = {}
    by_kind = [[h for h, k in zip(hosted[choose], kinds[choose]) if k == kind] for kind in sorted(set(kinds[choose]))]
    # K79: groups of as many training scenes as the test has of the kind.
    sizes = [max(len({v['scene'] for v, k in zip(test, kinds['test']) if k == kind}), 1) for kind in sorted(set(kinds[choose]))]
    grouped = [(v, scene_groups(v, n)) for v, n in zip(by_kind, sizes)]
    if args.groups:
        print('groups of scenes: ' + ', '.join(f'{kind} {len(g)} of {n}' for kind, (_, g), n in zip(sorted(set(kinds[choose])), grouped, sizes)))
    print('tier | threshold | split | kind | correct area: mean | worst 5% | listed / candidates | precision | recall | objects: precision | recall | faces a view: listed | visible | candidates')
    for target in (None,) + TIERS:
        if target is None:
            th = 0.0
        elif args.groups:
            th = threshold_by_scenes(grouped, target)
        else:
            th = threshold_for(by_kind, target)
        if th is None:
            print(f'tier {target}: not met on the training scenes even with every candidate listed')
            continue
        if target is not None:
            chosen[target] = th
            shares = [groups_meeting(v, g, th, target) for v, g in grouped]
            report.setdefault('group_shares', {})[f'{target[0]:.2f}/{target[1]:.2f}'] = shares
            print(f'tier {target}: threshold {th:.4f}; groups of {choose} scenes meeting it by kind: ' + ', '.join(f'{x:.3f}' for x in shares))
        for split in shown:
            for kind in sorted(set(kinds[split])):
                m = metrics([h for h, k in zip(hosted[split], kinds[split]) if k == kind], th)
                m['worst'] = worst_views([h for h, k in zip(hosted[split], kinds[split]) if k == kind], th)
                report['rows'].append({'target': target, 'split': split, 'kind': kind, **m})
                print(f'{"all" if target is None else format(target[0], ".2f") + "/" + format(target[1], ".2f")} | {th:.4f} | {split} | {kind} | {m["correct_area_mean"]:.4f} | {m["correct_area_worst5_mean"]:.4f} | {m["listed_over_candidates"]:.3f} | {m["precision"]:.3f} | {m["recall"]:.3f} | {m["objects_precision"]:.3f} | {m["objects_recall"]:.3f} | {m["listed_faces_mean"]:.1f} | {m["visible_faces_mean"]:.1f} | {m["candidates_mean"]:.1f}')
    print('the worst 5% of views: tier | split | kind | accuracy | the filter allows | visible faces | candidates | visible area')
    for r in report['rows']:
        w = r['worst']
        print(f"{r['target']} | {r['split']} | {r['kind']} | {w['mean']:.4f} | {w['filter_bound']:.4f} | {w['visible']:.1f} | {w['candidates']:.1f} | {w['area']:.3f}")
    with open(os.path.join(args.out, 'report.json'), 'w', encoding='utf-8', newline='\n') as f:
        json.dump(report, f, indent=1)
    if args.export:
        if args.load:
            # A model evaluated keeps the plan it was trained by: the data here may be another's.
            beside = os.path.join(os.path.dirname(args.load), 'plan.txt')
            plan = [line.strip() for line in open(beside, encoding='utf-8') if line.strip()] if os.path.isfile(beside) else None
        else:
            plan = plan_of(dirs, args.resume)
        export(model, test, args.export, chosen, device, 'objects' if args.objects else 'two-sided' if args.two_sided else 'open' if args.open else 'front', args.max_pairs, plan, 'half-weights' if args.half_weights else 'f32')
    print(f'parameters {report["parameters"]}, training {train_time:.0f} s')


if __name__ == '__main__':
    main()
