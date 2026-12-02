"""Two models of the session training compared with lists of the same length (T3.4j, K98;
docs/mimari/oturumlu-egitim.md "11.").

A model's list of a view is its candidates scored at or above a threshold, and its accuracy the visible area of the
listed faces over the view's visible area (K73). At its own first-tier threshold every model's weakest cell sits near
the tier's edge, so a better model shows a shorter list, not a higher accuracy. Here the earlier model keeps its own
threshold, and the new one takes the lowest threshold whose lists over all the views given are no longer in total.
With these lists, by cell of a kind and size (the first part of a scene's name): the mean accuracy and the mean of the
worst 5% of the views. The improvement is marked (K96) if the least worst-5% of the cells is at least 2 points above
the earlier model's and no cell's worst 5% falls by more than 1 point.

The scores are the GPU's: `tetra-viewer --infer <arrays> <export> --all --dump <dir>` for each directory of arrays
(the fixed test and the scoring scenes) and each model.

Usage: python tools/train/compare.py --arrays <dir>... --previous <dump>... --threshold <x> --new <dump>...
       (the dumps in the order of the arrays' directories)
"""

import argparse
import math
import os

import numpy as np


def load(arrays, dump):
    """A directory of arrays with a model's dump of it: each candidate's view, score and visible area (0 for a hidden
    one), each view's cell and visible area, and the visible faces no candidate is."""
    names = [line.split()[1].split('-')[0] for line in open(os.path.join(arrays, 'scenes.txt'), encoding='utf-8')]
    get = lambda name: np.load(os.path.join(arrays, name + '.npy'))
    view_scene, first_visible, visible_face, visible_area = get('view_scene'), get('view_visible'), get('visible_face').astype(np.int64), get('visible_area').astype(np.float64)
    faces = int(get('scene_faces')[-1])
    views = len(view_scene)
    index = np.load(os.path.join(dump, 'view_index.npy'))
    first = np.load(os.path.join(dump, 'view_candidates.npy'))
    face = np.load(os.path.join(dump, 'candidate_face.npy')).astype(np.int64)
    score = np.load(os.path.join(dump, 'scores.npy'))
    if not np.array_equal(index, np.arange(views)):
        raise SystemExit(f'{dump}: the dump is not of every view of {arrays} in order (tetra-viewer --infer --all --dump)')
    # 64 bits: a view's number times the faces passes 32 bits in a session's training arrays (numpy counts in 32 on
    # Windows).
    view = np.repeat(np.arange(views, dtype=np.int64), np.diff(first))
    # A candidate's visible area: the (view, face) pairs of the visible faces, which ascend, looked up.
    seen = np.repeat(np.arange(views, dtype=np.int64), np.diff(first_visible)) * faces + visible_face
    key = view * faces + face
    at = np.searchsorted(seen, key)
    hit = (at < len(seen)) & (seen[np.minimum(at, len(seen) - 1)] == key)
    area = np.where(hit, visible_area[np.minimum(at, len(seen) - 1)], 0.0)
    total = np.bincount(np.repeat(np.arange(views), np.diff(first_visible)), weights=visible_area, minlength=views)
    return {'cell': np.array([names[s] for s in view_scene]), 'view': view, 'score': score, 'area': area, 'total': total, 'views': views,
            'visible': len(seen), 'candidates_visible': int(hit.sum())}


def accuracy(part, threshold):
    """K73's accuracy of each view at a threshold, and the faces listed."""
    listed = part['score'] >= threshold
    got = np.bincount(part['view'][listed], weights=part['area'][listed], minlength=part['views'])
    return np.where(part['total'] > 0, got / np.maximum(part['total'], 1e-300), 1.0), int(listed.sum())


def mean_and_worst(values):
    """The mean and the mean of the lowest 5% (one at least)."""
    values = np.sort(values)
    return float(values.mean()), float(values[:max(1, math.ceil(0.05 * len(values)))].mean())


def cells_of(parts, threshold):
    """By cell: views, mean accuracy, worst 5%, faces listed a view; and the faces listed in all."""
    out, length = {}, 0
    for part in parts:
        correct, listed = accuracy(part, threshold)
        length += listed
        per_view = np.bincount(part['view'][part['score'] >= threshold], minlength=part['views'])
        for cell in dict.fromkeys(part['cell']):
            own = part['cell'] == cell
            mean, worst = mean_and_worst(correct[own])
            out[cell] = (int(own.sum()), mean, worst, float(per_view[own].mean()))
    return out, length


def equal_length(parts, length):
    """The lowest threshold at which the lists of all the views hold `length` faces at most."""
    scores = np.sort(np.concatenate([p['score'] for p in parts]))[::-1]
    if length >= len(scores):
        return 0.0
    if length <= 0:
        return float(np.nextafter(scores[0], np.float32(np.inf)))
    # The length-th greatest score lists `length` faces unless the next ones equal it; then the next greater score.
    at = length - 1
    while at >= 0 and scores[at] == scores[length]:
        at -= 1
    return float(scores[at]) if at >= 0 else float(np.nextafter(scores[0], np.float32(np.inf)))


def main():
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--arrays', nargs='+', required=True, help='the directories of the arrays: the fixed test and the scoring scenes')
    ap.add_argument('--previous', nargs='+', required=True, help="the earlier model's dump of each")
    ap.add_argument('--threshold', type=float, required=True, help="the earlier model's own first-tier threshold")
    ap.add_argument('--new', nargs='+', help="the new model's dump of each; without it the earlier model alone is told")
    args = ap.parse_args()
    if len(args.previous) != len(args.arrays) or (args.new and len(args.new) != len(args.arrays)):
        ap.error('a dump for each directory of arrays, in their order')
    previous = [load(a, d) for a, d in zip(args.arrays, args.previous)]
    before, length = cells_of(previous, args.threshold)
    views = sum(p['views'] for p in previous)
    print(f'the earlier model at {args.threshold:.6g}: {length} faces listed in {views} views')
    if not args.new:
        print('cell | views | mean | worst 5% | listed a view')
        for cell, (n, mean, worst, listed) in before.items():
            print(f'{cell} | {n} | {mean:.4f} | {worst:.4f} | {listed:.1f}')
        print(f'the least worst 5% of the cells: {min(v[2] for v in before.values()):.4f}')
        return
    new = [load(a, d) for a, d in zip(args.arrays, args.new)]
    threshold = equal_length(new, length)
    after, new_length = cells_of(new, threshold)
    print(f'the new model at {threshold:.6g}: {new_length} faces listed (the lowest threshold with no more than the earlier model)')
    print('cell | views | earlier: mean | worst 5% | listed a view | new: mean | worst 5% | listed a view | worst 5%: new - earlier')
    for cell, (n, mean, worst, listed) in before.items():
        m, w, l = after[cell][1:]
        print(f'{cell} | {n} | {mean:.4f} | {worst:.4f} | {listed:.1f} | {m:.4f} | {w:.4f} | {l:.1f} | {100 * (w - worst):+.2f}')
    least = (min(v[2] for v in before.values()), min(v[2] for v in after.values()))
    fall = min(after[c][2] - before[c][2] for c in before)
    marked = least[1] - least[0] >= 0.02 and fall >= -0.01
    print(f'the least worst 5% of the cells: {least[0]:.4f} -> {least[1]:.4f} ({100 * (least[1] - least[0]):+.2f} points; 2 asked); the greatest fall of a cell {100 * min(fall, 0.0):.2f} points (1 allowed)')
    print('marked improvement (K96, K98): ' + ('yes' if marked else 'no'))


if __name__ == '__main__':
    main()
