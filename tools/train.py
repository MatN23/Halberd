#!/usr/bin/env python3
"""Train an RCNN net (version 1: 768 inputs; version 2: king buckets) from 100-byte datagen records.
Uses CUDA, Apple MPS or CPU. --init warm-starts from the previous net, which is how rounds build on each other."""
import argparse, os, queue, resource, struct, sys, threading, time
import numpy as np, torch, torch.nn.functional as F

def features(recs, v2):
    """(n, 2, 32) feature indices per perspective (side to move first), padded with the last row."""
    n = len(recs); pad = 8 * 768 if v2 else 768
    bits = np.unpackbits(recs[:, :96], axis=1, bitorder='little').reshape(n, 12, 64)
    r, slot, sq = np.nonzero(bits)
    pos = np.arange(len(r)) - np.searchsorted(r, r, side='left')
    keep = pos < 32; r, slot, sq, pos = r[keep], slot[keep], sq[keep], pos[keep]
    colour, piece = slot // 6, slot % 6
    out = np.full((n, 2, 32), pad, np.int16)
    stm = recs[:, 96].astype(np.int64)
    for p in (0, 1):
        s = sq ^ (56 * p)
        base = 0
        if v2:
            k = np.zeros(n, np.int64); own = (colour == p) & (piece == 5); k[r[own]] = sq[own] ^ (56 * p)
            flip = np.where(k % 8 >= 4, 7, 0); k ^= flip
            rank, file = k // 8, k % 8
            bucket = np.select([rank == 0, rank == 1, rank <= 3], [file, 4 + file // 2, 6], 7)
            s = s ^ flip[r]; base = bucket[r] * 768
        idx = base + ((colour != p) * 6 + piece) * 64 + s
        half = (stm[r] != p).astype(np.int64)  # 0 when this perspective is the side to move
        out[r, half, pos] = idx
    return out

def load_net(path):
    b = open(path, 'rb').read()
    assert b[:4] == b'RCNN', 'not an RCNN file'
    ver, h = struct.unpack_from('<II', b, 4)
    inputs, off = (768, 12) if ver == 1 else (struct.unpack_from('<I', b, 12)[0], 16)
    a = np.frombuffer(b, '<i2', inputs * h + 3 * h, off).astype(np.float32)
    bias = struct.unpack_from('<i', b, len(b) - 4)[0]
    return ver, h, a[:inputs * h].reshape(inputs, h) / 255, a[inputs * h:inputs * h + h] / 255, a[-2 * h:] / 256, bias / (255 * 256)

def save_net(path, ver, w, b, wo, bo):
    q = lambda x, s: np.clip(np.rint(x.detach().cpu().numpy() * s), -32767, 32767).astype('<i2').tobytes()
    head = b'RCNN' + struct.pack('<II', ver, w.shape[1]) + (struct.pack('<I', w.shape[0] - 1) if ver == 2 else b'')
    open(path, 'wb').write(head + q(w[:-1], 255) + q(b, 255) + q(wo, 256) + struct.pack('<i', int(round(float(bo) * 255 * 256))))

BLOCK = 8192  # records read from disk in one piece

class Data:
    """Records stay on disk. A shuffle buffer is built from many random blocks, so memory use does not grow with the file."""
    def __init__(self, files, seed):
        self.files = files
        self.blocks = []
        for f, path in enumerate(files):
            n = os.path.getsize(path) // 100
            self.blocks += [(f, start, min(BLOCK, n - start)) for start in range(0, n, BLOCK)]
        self.total = sum(b[2] for b in self.blocks)
        rng = np.random.default_rng(seed)
        order = rng.permutation(len(self.blocks))
        # Hold out about 2% of blocks (at most 2 million positions). Tiny files hold out the end instead.
        k = min(max(1, len(order) // 50), 2_000_000 // BLOCK)
        if len(self.blocks) > 1:
            self.val = [self.blocks[i] for i in order[:k]]
            self.train = [self.blocks[i] for i in order[k:]]
        else:
            f, start, n = self.blocks[0]; cut = n - max(1, n // 20)
            self.train, self.val = [(f, 0, cut)], [(f, cut, n - cut)]

    def read(self, blocks):
        return np.concatenate([np.fromfile(self.files[f], np.uint8, n * 100, offset=start * 100) for f, start, n in sorted(blocks)]).reshape(-1, 100)

def targets(recs, lam):
    score = recs[:, 98:100].copy().view('<i2')[:, 0].astype(np.float32)
    res = recs[:, 97].astype(np.float32) / 2
    res = np.where(recs[:, 96] == 0, res, 1 - res)
    return (lam / (1 + np.exp(-score / 400)) + (1 - lam) * res).astype(np.float32)

def batches(data, blocks, a, rng=None):
    """Yield (features, targets), prepared on a background thread so the GPU is not kept waiting."""
    q = queue.Queue(maxsize=8)
    per_buffer = max(1, a.buffer // BLOCK)
    def work():
        try:
            order = rng.permutation(len(blocks)) if rng is not None else np.arange(len(blocks))
            for i in range(0, len(order), per_buffer):
                buf = data.read([blocks[j] for j in order[i:i + per_buffer]])
                idx = rng.permutation(len(buf)) if rng is not None else np.arange(len(buf))
                for j in range(0, len(idx), a.batch):
                    r = buf[idx[j:j + a.batch]]
                    q.put((features(r, a.version == 2), targets(r, a.lam)))
            q.put(None)
        except BaseException as e:
            q.put(e)
    threading.Thread(target=work, daemon=True).start()
    while (item := q.get()) is not None:
        if isinstance(item, BaseException): raise item
        yield item

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('data', nargs='+'); ap.add_argument('--out', required=True); ap.add_argument('--init', default='')
    ap.add_argument('--hidden', type=int, default=256); ap.add_argument('--version', type=int, default=1, choices=(1, 2))
    ap.add_argument('--epochs', type=int, default=25); ap.add_argument('--batch', type=int, default=16384)
    ap.add_argument('--lr', type=float, default=1e-3); ap.add_argument('--lambda', dest='lam', type=float, default=1.0)
    ap.add_argument('--threads', type=int, default=0); ap.add_argument('--seed', type=int, default=1)
    ap.add_argument('--buffer', type=int, default=4_000_000, help='positions held in RAM for shuffling (100 bytes each)')
    a = ap.parse_args()
    torch.manual_seed(a.seed)
    if a.threads: torch.set_num_threads(a.threads)
    dev = 'cuda' if torch.cuda.is_available() else 'mps' if torch.backends.mps.is_available() else 'cpu'
    data = Data(a.data, a.seed)
    assert data.total >= 1000, 'need at least 1000 positions'
    rng = np.random.default_rng(a.seed)
    inputs = 8 * 768 if a.version == 2 else 768
    w = torch.randn(inputs + 1, a.hidden) * 0.05; b = torch.full((a.hidden,), 0.1); wo = torch.randn(2 * a.hidden) * 0.05; bo = torch.zeros(())
    if a.init:
        ver, h, iw, ib, iwo, ibo = load_net(a.init)
        if (ver, h) != (a.version, a.hidden):
            sys.exit(f'--init is version {ver} hidden {h}; match it or drop --init')
        w[:-1] = torch.from_numpy(iw.copy()); b = torch.from_numpy(ib.copy()); wo = torch.from_numpy(iwo.copy()); bo = torch.tensor(float(ibo))
        print('warm start from', a.init)
    w[-1] = 0
    params = [p.to(dev).requires_grad_(True) for p in (w, b, wo, bo)]
    w, b, wo, bo = params
    opt = torch.optim.Adam(params, lr=a.lr)
    sch = torch.optim.lr_scheduler.CosineAnnealingLR(opt, a.epochs, eta_min=a.lr / 10)
    def loss_of(x, t):
        x = torch.from_numpy(x.astype(np.int64)).to(dev)
        acc = F.embedding_bag(x.reshape(-1, 32), w, mode='sum', padding_idx=inputs).reshape(len(t), 2, -1) + b
        out = acc.clamp(0, 1).reshape(len(t), -1) @ wo + bo
        return ((torch.sigmoid(out) - torch.from_numpy(t).to(dev)) ** 2).mean()
    @torch.no_grad()
    def validate():
        total = count = 0
        for x, t in batches(data, data.val, a):
            total += float(loss_of(x, t)) * len(t); count += len(t)
        return total / count
    best = validate()
    save_net(a.out, a.version, *params)
    n_train = sum(x[2] for x in data.train)
    print(f'device {dev}: {n_train} train, {data.total - n_train} validation, starting val loss {best:.6f}', flush=True)
    for ep in range(1, a.epochs + 1):
        t0 = last = time.time(); done = 0
        for x, t in batches(data, data.train, a, rng):
            opt.zero_grad(set_to_none=True); loss_of(x, t).backward(); opt.step()
            with torch.no_grad(): w.clamp_(-1.98, 1.98); w[-1] = 0
            done += len(t)
            if time.time() - last > 30:
                last = time.time(); print(f'  epoch {ep}: {done / n_train:.1%}, {done / (last - t0):,.0f} positions/s', flush=True)
        sch.step(); v = validate()
        note = ''
        if v < best: best = v; save_net(a.out, a.version, *params); note = ' saved'  # kept even if the run is stopped later
        print(f'epoch {ep} val {v:.6f} ({time.time() - t0:.1f}s){note}', flush=True)
    peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / (1024 ** 3 if sys.platform == 'darwin' else 1024 ** 2)
    print('best val', f'{best:.6f}', '->', a.out, f'| peak RAM {peak:.1f} GB')

if __name__ == '__main__': main()