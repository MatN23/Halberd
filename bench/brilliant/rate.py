#!/usr/bin/env python3
"""Brilliancy rate of an engine. Run from anywhere:  python bench/brilliant/rate.py --net nnue/big512.nnue
Position test: how often the engine plays the reference move (refs.json).
Game test (--pgn files): sacrifices passing common.py's rule, per 100 moves, judged by Stockfish."""
import argparse, glob, json, os, re, shutil, sys
from multiprocessing import Pool
from multiprocessing.util import Finalize
import chess, chess.engine, chess.pgn
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import common

sf = None
def start_referee(path):
    global sf
    sf = chess.engine.SimpleEngine.popen_uci(path)
    sf.configure({'Hash': 64})
    # Close Stockfish when the worker exits, or its helper thread would keep the worker alive.
    Finalize(None, sf.quit, exitpriority=10)

def judge(job):
    name, game, fen, uci = job
    b = chess.Board(fen)
    return name, game, common.judge(sf, b, chess.Move.from_uci(uci), 250000)[0]

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--engine', default=os.path.join(HERE, '../../target/release/halberd'))
    ap.add_argument('--net', default='', help='NNUE file; leave out for the classical evaluation')
    ap.add_argument('--time', type=float, default=0.1, help='seconds per position')
    ap.add_argument('--pgn', nargs='*', default=[])
    ap.add_argument('--workers', type=int, default=8)
    ap.add_argument('--stockfish', default=shutil.which('stockfish'))
    a = ap.parse_args()

    refs = json.load(open(os.path.join(HERE, 'refs.json')))
    e = chess.engine.SimpleEngine.popen_uci(os.path.abspath(a.engine))
    e.configure({'Hash': 64})
    if a.net:
        if not os.path.isfile(a.net): sys.exit(f'net not found: {a.net}')
        e.configure({'EvalFile': os.path.abspath(a.net)})
        e.configure({'UseNNUE': True})
    found = []
    for r in refs:
        move = e.play(chess.Board(r['fen']), chess.engine.Limit(time=a.time), game=object()).move
        found.append(move.uci() in r['moves'])
    e.quit()
    print(f'\nPosition test ({a.time}s per move, net: {a.net or "classical"})')
    for label, want in (('Famous brilliancies', lambda r: r['set'] == 'famous'),
                        ('Tactical suite (WAC)', lambda r: r['set'] == 'wac'),
                        ('Sacrifices in the suite', lambda r: r['set'] == 'wac' and r['detector'])):
        hits = [f for r, f in zip(refs, found) if want(r)]
        print(f'  {label:<24} {sum(hits)}/{len(hits)}  ({100 * sum(hits) / max(1, len(hits)):.1f}%)')

    paths = [p for pattern in a.pgn for p in glob.glob(pattern)]
    if not a.pgn: return
    if not paths: sys.exit('no PGN files matched')
    if not a.stockfish: sys.exit('Stockfish not found; use --stockfish PATH')
    jobs, games, moves, number = [], {}, {}, 0
    for path in paths:
        with open(path) as f:
            while (g := chess.pgn.read_game(f)):
                number += 1
                b = g.board()
                for m in g.mainline_moves():
                    name = g.headers['White' if b.turn else 'Black']
                    moves[name] = moves.get(name, 0) + 1
                    games.setdefault(name, set()).add(number)
                    # Only material offers go to Stockfish; this filter is cheap.
                    if common.offered(b, m) >= 200: jobs.append((name, number, b.fen(), m.uci()))
                    b.push(m)
    print(f'\nGame test: {number} games, {len(jobs)} material offers to check', flush=True)
    count, with_one = {}, {}
    with Pool(a.workers, initializer=start_referee, initargs=(a.stockfish,)) as pool:
        for done, (name, game, ok) in enumerate(pool.imap_unordered(judge, jobs, chunksize=4), 1):
            if ok:
                count[name] = count.get(name, 0) + 1
                with_one.setdefault(name, set()).add(game)
            if done % 500 == 0: print(f'  checked {done}/{len(jobs)}', flush=True)
        pool.close()
        pool.join()
    for name in sorted(moves):
        c, n = count.get(name, 0), len(games[name])
        print(f'  {name:<14} {100 * c / moves[name]:.2f} per 100 moves | {c} candidates | '
              f'{len(with_one.get(name, ()))}/{n} games ({100 * len(with_one.get(name, ())) / n:.0f}%)')

if __name__ == '__main__':
    main()
