"""Judge sacrifices chosen on ordinary positions and played in the match games. Resumable."""
import chess, chess.pgn, json, os, time
from common import *
sf = referee(); t0 = time.time()
cache = json.load(open('judged.json')) if os.path.exists('judged.json') else {}
def candidate(fen, u):
    k = fen + ' ' + u
    if k not in cache:
        b = chess.Board(fen); ok, d = judge(sf, b, chess.Move.from_uci(u), 250000)
        cache[k] = [ok, d['offer'], d.get('score'), d.get('best')]
    return cache[k]
jobs = []
moves, ordinary = json.load(open('moves.json')), json.load(open('ordinary.json'))
for name, o in moves.items(): jobs += [(('ord', name, i), f, u) for i, (f, u) in enumerate(zip(ordinary, o['ordinary']))]
for match, path, label in (('classical', '../vs_gossan.pgn', 'halberd-classical'), ('samenet', '../nnue/vs_gossan.pgn', 'halberd-nnue')):
    with open(path) as f:
        n = 0
        while (g := chess.pgn.read_game(f)):
            if g.headers['Result'] == '*': continue
            n += 1; b = g.board()
            for m in g.mainline_moves():
                white = b.turn
                eng = g.headers['White' if white else 'Black']
                jobs.append((('game', match, label if eng == 'halberd' else 'yours-nnue', n), b.fen(), m.uci()))
                b.push(m)
done, res = 0, []
for key, fen, u in jobs:
    if time.time() - t0 > 265: break
    res.append((key, candidate(fen, u))); done += 1
json.dump(cache, open('judged.json', 'w'))
print('processed', done, 'of', len(jobs))
if done == len(jobs):
    for name in moves:
        r = [c for k, c in res if k[0] == 'ord' and k[1] == name]
        sac = sum(c[1] >= 200 for c in r); ok = sum(c[0] for c in r)
        bad = sum(c[1] >= 200 and c[2] is not None and c[2] < c[3] - 150 for c in r)
        print('ordinary', name, 'positions', len(r), 'offers', sac, 'candidates', ok, 'unsound', bad)
    groups = {}
    for k, c in res:
        if k[0] == 'game': groups.setdefault((k[1], k[2]), []).append((k[3], c))
    for g, r in groups.items():
        games = {n for n, _ in r}; hit = [n for n, c in r if c[0]]
        print('games', g, 'moves', len(r), 'games', len(games), 'candidates', len(hit), 'per100', round(100 * len(hit) / len(r), 2), 'games_with', len(set(hit)))
sf.quit()
