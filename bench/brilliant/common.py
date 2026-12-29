"""Independent sacrifice classifier. Stockfish is the referee; neither tested engine is involved."""
import chess, chess.engine
V = {1: 100, 2: 320, 3: 330, 4: 500, 5: 950, 6: 20000}
def see_capture(b, sq):
    """Best material the side to move can win by capturing on sq (0 if capturing is not worth it)."""
    caps = [m for m in b.legal_moves if m.to_square == sq and b.is_capture(m)]
    if not caps or b.piece_type_at(sq) is None: return 0
    m = min(caps, key=lambda m: V[b.piece_type_at(m.from_square)])
    gain = V[b.piece_type_at(sq)]
    b.push(m); gain -= see_capture(b, sq); b.pop()
    return max(0, gain)
def offered(b, m):
    """Material conceded by m: the opponent's best exchange afterwards minus what m itself captured."""
    got = 100 if b.is_en_passant(m) else V[b.piece_type_at(m.to_square)] if b.is_capture(m) else 0
    b.push(m)
    best = max((see_capture(b, s) for s in chess.SquareSet(b.occupied_co[not b.turn])
                if b.piece_type_at(s) not in (1, 6)), default=0)
    b.pop()
    return best - got

def referee():
    e = chess.engine.SimpleEngine.popen_uci('/usr/games/stockfish'); e.configure({'Hash': 64}); return e
def cp(info, b): return info['score'].pov(b.turn).score(mate_score=30000)
def judge(sf, b, m, nodes=600000):
    """Candidate = offers >= 200 cp, within 50 cp of the best move, not worse than -50, and not already won without it."""
    off = offered(b, m)
    if off < 200: return False, {'offer': off}
    top = sf.analyse(b, chess.engine.Limit(nodes=nodes), multipv=2, game=object())
    best = cp(top[0], b)
    mine = best if top[0]['pv'][0] == m else cp(sf.analyse(b, chess.engine.Limit(nodes=nodes), root_moves=[m], game=object()), b)
    alts = [cp(i, b) for i in top if i['pv'][0] != m]
    ok = mine >= -50 and mine >= min(best, 2000) - 50 and (not alts or alts[0] < 500)
    return ok, {'offer': off, 'score': mine, 'best': best, 'alt': alts[0] if alts else None}
