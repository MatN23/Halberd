import chess, json
from common import *
G = {
'Morphy, Opera 1858': ('e4 e5 Nf3 d6 d4 Bg4 dxe5 Bxf3 Qxf3 dxe5 Bc4 Nf6 Qb3 Qe7 Nc3 c6 Bg5 b5 Nxb5 cxb5 Bxb5+ Nbd7 O-O-O Rd8 Rxd7 Rxd7 Rd1 Qe6 Bxd7+ Nxd7 Qb8+ Nxb8 Rd8#', ['10w','13w','16w']),
'Anderssen, Immortal 1851': ('e4 e5 f4 exf4 Bc4 Qh4+ Kf1 b5 Bxb5 Nf6 Nf3 Qh6 d3 Nh5 Nh4 Qg5 Nf5 c6 g4 Nf6 Rg1 cxb5 h4 Qg6 h5 Qg5 Qf3 Ng8 Bxf4 Qf6 Nc3 Bc5 Nd5 Qxb2 Bd6 Bxg1 e5 Qxa1+ Ke2 Na6 Nxg7+ Kd8 Qf6+ Nxf6 Be7#', ['11w','18w','22w']),
'Anderssen, Evergreen 1852': ('e4 e5 Nf3 Nc6 Bc4 Bc5 b4 Bxb4 c3 Ba5 d4 exd4 O-O d3 Qb3 Qf6 e5 Qg6 Re1 Nge7 Ba3 b5 Qxb5 Rb8 Qa4 Bb6 Nbd2 Bb7 Ne4 Qf5 Bxd3 Qh5 Nf6+ gxf6 exf6 Rg8 Rad1 Qxf3 Rxe7+ Nxe7 Qxd7+ Kxd7 Bf5+ Ke8 Bd7+ Kf8 Bxe7#', ['19w','21w']),
'Rubinstein 1907': ('d4 d5 Nf3 e6 e3 c5 c4 Nc6 Nc3 Nf6 dxc5 Bxc5 a3 a6 b4 Bd6 Bb2 O-O Qd2 Qe7 Bd3 dxc4 Bxc4 b5 Bd3 Rd8 Qe2 Bb7 O-O Ne5 Nxe5 Bxe5 f4 Bc7 e4 Rac8 e5 Bb6+ Kh1 Ng4 Be4 Qh4 g3 Rxc3 gxh4 Rd2 Qxd2 Bxe4+ Qg2 Rh3', ['22b','23b','25b']),
'Fischer 1956': ('Nf3 Nf6 c4 g6 Nc3 Bg7 d4 O-O Bf4 d5 Qb3 dxc4 Qxc4 c6 e4 Nbd7 Rd1 Nb6 Qc5 Bg4 Bg5 Na4 Qa3 Nxc3 bxc3 Nxe4 Bxe7 Qb6 Bc4 Nxc3 Bc5 Rfe8+ Kf1 Be6', ['11b','17b']),
'Kasparov 1999': ('e4 d6 d4 Nf6 Nc3 g6 Be3 Bg7 Qd2 c6 f3 b5 Nge2 Nbd7 Bh6 Bxh6 Qxh6 Bb7 a3 e5 O-O-O Qe7 Kb1 a6 Nc1 O-O-O Nb3 exd4 Rxd4 c5 Rd1 Nb6 g3 Kb8 Na5 Ba8 Bh3 d5 Qf4+ Ka7 Rhe1 d4 Nd5 Nbxd5 exd5 Qd6 Rxd4 cxd4 Re7+ Kb6 Qxd4+ Kxa5 b4+ Ka4 Qc3 Qxd5 Ra7 Bb7 Rxb7 Qc4 Qxf6 Kxa3 Qxa6+ Kxb4 c3+ Kxc3 Qa1+ Kd2 Qb2+ Kd1 Bf1', ['24w','25w','36w']),
'Marshall 1912': ('d4 e6 e4 d5 Nc3 c5 Nf3 Nc6 exd5 exd5 Be2 Nf6 O-O Be7 Bg5 O-O dxc5 Be6 Nd4 Bxc5 Nxe6 fxe6 Bg4 Qd6 Bh3 Rae8 Qd2 Bb4 Bxf6 Rxf6 Rad1 Qc5 Qe2 Bxc3 bxc3 Qxc3 Rxd5 Nd4 Qh5 Ref8 Re5 Rh6 Qg5 Rxh3 Rc5 Qg3', ['23b']),
}
sf = referee(); out = []
for name, (moves, marks) in G.items():
    b = chess.Board()
    try:
        for s in moves.split():
            key = f"{b.fullmove_number}{'w' if b.turn else 'b'}"
            m = b.parse_san(s)
            if key in marks:
                ok, d = judge(sf, b, m, 1500000)
                out.append({'set': 'famous', 'id': f'{name} {key} {s}', 'fen': b.fen(), 'moves': [m.uci()], 'detector': ok, **d})
            b.push(m)
    except ValueError as e: print('BAD', name, e)
if __import__('os').path.exists('wac.epd'):
    for line in open('wac.epd'):
        if not line.strip(): continue
        b = chess.Board(); ops = b.set_epd(line.strip())
        sols = ops.get('bm', [])
        if not sols: continue
        ok = any(judge(sf, b, m, 300000)[0] for m in sols)
        quiet = all(not b.is_capture(m) and not b.gives_check(m) for m in sols)
        out.append({'set': 'wac', 'id': ops.get('id', ''), 'fen': b.fen(), 'moves': [m.uci() for m in sols], 'detector': ok, 'quiet': quiet})
json.dump(out, open('refs.json', 'w'))
for r in out:
    if r['set'] == 'famous': print(r['id'], r['detector'], r['offer'], r.get('score'), r.get('best'), r.get('alt'))
w = [r for r in out if r['set'] == 'wac']
print('wac', len(w), 'sacrifice', sum(r['detector'] for r in w), 'quiet', sum(r['quiet'] for r in w))
sf.quit()
