"""Run each engine setup on the reference positions plus ordinary positions from the match games (100 ms/move)."""
import chess, chess.engine, chess.pgn, json, random, sys
from common import *
NET = '/home/claude/base/nnue/net_r3.nnue'
H, G = '/home/claude/halberd/target/release/halberd', '/home/claude/base/target/release/chess_uci'
CFG = {'halberd-classical': (H, False), 'halberd-nnue': (H, True), 'yours-classical': (G, False), 'yours-nnue': (G, True)}
refs = json.load(open('refs.json'))
rng = random.Random(1); pool = []
for path in ('../vs_gossan.pgn', '../nnue/vs_gossan.pgn'):
    with open(path) as f:
        while (g := chess.pgn.read_game(f)):
            b = g.board()
            for m in g.mainline_moves():
                if b.fullmove_number > 15: pool.append(b.fen())
                b.push(m)
ordinary = rng.sample(pool, 300)
json.dump(ordinary, open('ordinary.json', 'w'))
out = json.load(open('moves.json')) if __import__('os').path.exists('moves.json') else {}
for name, (path, nn) in [(k, CFG[k]) for k in sys.argv[1:]]:
    e = chess.engine.SimpleEngine.popen_uci(path)
    e.configure({'Hash': 64})
    if nn: e.configure({'EvalFile': NET}); e.configure({'UseNNUE': True})
    def move(fen): return e.play(chess.Board(fen), chess.engine.Limit(time=0.1), game=object()).move.uci()
    out[name] = {'refs': [move(r['fen']) for r in refs], 'ordinary': [move(f) for f in ordinary]}
    e.quit()
json.dump(out, open('moves.json', 'w'))
for name, o in out.items():
    hit = lambda pred: (sum(o['refs'][i] in r['moves'] for i, r in enumerate(refs) if pred(r)), sum(1 for r in refs if pred(r)))
    print(name, 'famous', hit(lambda r: r['set'] == 'famous'), 'famous-flagged', hit(lambda r: r['set'] == 'famous' and r['detector']),
          'wac-all', hit(lambda r: r['set'] == 'wac'), 'wac-sac', hit(lambda r: r['set'] == 'wac' and r['detector']),
          'wac-quiet', hit(lambda r: r['set'] == 'wac' and r.get('quiet')))
