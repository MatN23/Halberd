"""Play fast Stockfish games from the first 3000 openings; write quiet positions as 'FEN;cp_white_stm_relative'."""
import chess, chess.engine, random, sys, time
seed, secs, out = int(sys.argv[1]), float(sys.argv[2]), sys.argv[3]
rng = random.Random(seed)
lines = [l.split() for l in open('/home/claude/base/nnue/openings_4000.txt') if not l.startswith('#')][:3000]
sf = chess.engine.SimpleEngine.popen_uci('/usr/games/stockfish')
end, n = time.time() + secs, 0
with open(out, 'a') as f:
    while time.time() < end:
        b = chess.Board()
        for m in rng.choice(lines): b.push_uci(m)
        lost = 0
        while not b.is_game_over() and b.ply() < 220 and time.time() < end:
            infos = sf.analyse(b, chess.engine.Limit(nodes=4000), multipv=3)
            best = infos[0]['score'].pov(b.turn).score(mate_score=30000)
            move = infos[0]['pv'][0]
            if abs(best) < 2000 and not b.is_check() and not b.is_capture(move) and not move.promotion:
                f.write(f'{b.fen()};{best}\n'); n += 1
            ok = [i['pv'][0] for i in infos if i['score'].pov(b.turn).score(mate_score=30000) >= best - 120]
            r = rng.random()
            if r < 0.03: move = rng.choice(list(b.legal_moves))
            elif r < 0.30: move = rng.choice(ok)
            lost = lost + 1 if abs(best) > 1500 else 0
            if lost > 6: break
            b.push(move)
sf.quit(); print(n)
