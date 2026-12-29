#!/usr/bin/env python3
"""Train an RCNN net (version 1: 768 inputs; version 2: king buckets) from 100-byte datagen records.
Uses CUDA, Apple MPS or CPU. --init warm-starts from the previous net, which is how rounds build on each other."""
import argparse, copy, struct, sys, time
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

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('data', nargs='+'); ap.add_argument('--out', required=True); ap.add_argument('--init', default='')
    ap.add_argument('--hidden', type=int, default=256); ap.add_argument('--version', type=int, default=1, choices=(1, 2))
    ap.add_argument('--epochs', type=int, default=25); ap.add_argument('--batch', type=int, default=16384)
    ap.add_argument('--lr', type=float, default=1e-3); ap.add_argument('--lambda', dest='lam', type=float, default=1.0)
    ap.add_argument('--threads', type=int, default=0); ap.add_argument('--seed', type=int, default=1)
    a = ap.parse_args()
    torch.manual_seed(a.seed)
    if a.threads: torch.set_num_threads(a.threads)
    dev = 'cuda' if torch.cuda.is_available() else 'mps' if torch.backends.mps.is_available() else 'cpu'
    maps = [np.memmap(f, np.uint8, 'r') for f in a.data]
    data = [m[:len(m) // 100 * 100].reshape(-1, 100) for m in maps]
    total = sum(map(len, data))
    assert total >= 1000, 'need at least 1000 positions'
    X = np.empty((total, 2, 32), np.int16); score = np.empty(total, np.float32); res = np.empty(total, np.float32); o = 0
    for d in data:
        for i in range(0, len(d), 200000):
            c = np.array(d[i:i + 200000]); n = len(c)
            X[o:o + n] = features(c, a.version == 2); score[o:o + n] = c[:, 98:100].copy().view('<i2')[:, 0]; res[o:o + n] = c[:, 97] / 2
            o += n
    stm = np.concatenate([np.array(d[:, 96]) for d in data])
    res = np.where(stm == 0, res, 1 - res)
    target = (a.lam / (1 + np.exp(-score / 400)) + (1 - a.lam) * res).astype(np.float32)
    # Hold out whole blocks of positions, spread over all files, so validation games are not trained on.
    rng = np.random.default_rng(a.seed)
    block = np.arange(total) // 512
    held = rng.random(block[-1] + 1) < 0.05
    if not held.any(): held[-1] = True
    val, train = np.flatnonzero(held[block]), np.flatnonzero(~held[block])
    inputs = 8 * 768 if a.version == 2 else 768
    w = torch.randn(inputs + 1, a.hidden) * 0.05; b = torch.full((a.hidden,), 0.1); wo = torch.randn(2 * a.hidden) * 0.05; bo = torch.zeros(())
    if a.init:
        ver, h, iw, ib, iwo, ibo = load_net(a.init)
        if (ver, h) == (a.version, a.hidden):
            w[:-1] = torch.from_numpy(iw.copy()); b = torch.from_numpy(ib.copy()); wo = torch.from_numpy(iwo.copy()); bo = torch.tensor(float(ibo))
            print('warm start from', a.init)
        else:
            sys.exit(f'--init is version {ver} hidden {h}; match it or drop --init')
    w[-1] = 0
    params = [p.to(dev).requires_grad_(True) for p in (w, b, wo, bo)]
    w, b, wo, bo = params
    opt = torch.optim.Adam(params, lr=a.lr)
    sch = torch.optim.lr_scheduler.CosineAnnealingLR(opt, a.epochs, eta_min=a.lr / 10)
    def loss_of(idx):
        x = torch.from_numpy(X[idx].astype(np.int64)).to(dev)
        acc = F.embedding_bag(x.reshape(-1, 32), w, mode='sum', padding_idx=inputs).reshape(len(idx), 2, -1) + b
        out = acc.clamp(0, 1).reshape(len(idx), -1) @ wo + bo
        return ((torch.sigmoid(out) - torch.from_numpy(target[idx]).to(dev)) ** 2).mean()
    @torch.no_grad()
    def validate(): return sum(float(loss_of(val[i:i + a.batch])) * len(val[i:i + a.batch]) for i in range(0, len(val), a.batch)) / len(val)
    best, state = validate(), [p.detach().clone() for p in params]
    print(f'device {dev}: {len(train)} train, {len(val)} validation, starting val loss {best:.6f}', flush=True)
    for ep in range(1, a.epochs + 1):
        t = time.time(); rng.shuffle(train)
        for i in range(0, len(train), a.batch):
            opt.zero_grad(set_to_none=True); loss_of(train[i:i + a.batch]).backward(); opt.step()
            with torch.no_grad(): w.clamp_(-1.98, 1.98); w[-1] = 0
        sch.step(); v = validate()
        if v < best: best, state = v, [p.detach().clone() for p in params]
        print(f'epoch {ep} val {v:.6f} ({time.time() - t:.1f}s)', flush=True)
    save_net(a.out, a.version, *state)
    print('best val', f'{best:.6f}', '->', a.out)
if __name__ == '__main__': main()
