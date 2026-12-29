"""Minimal fake Lichess: one AI challenge, the opponent plays random legal moves. Exit code 0 = bot played a full exchange."""
import json, queue, random, subprocess, threading, os, sys, chess
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
events, states = queue.Queue(), queue.Queue()
board, moves, result = chess.Board(), [], {'bot_moves': 0, 'challenge': None}
def state(status='started'): return {'type': 'gameState', 'moves': ' '.join(moves), 'wtime': 600000, 'btime': 600000, 'winc': 5000, 'binc': 5000, 'status': status, **({'winner': 'black' if board.turn else 'white'} if status == 'mate' else {})}
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send(self, obj): self.wfile.write((json.dumps(obj) + '\n').encode()); self.wfile.flush()
    def head(self): self.send_response(200); self.end_headers()
    def do_GET(self):
        self.head()
        if self.path == '/api/account': self.send({'id': 'halberdbot', 'title': 'BOT'})
        elif self.path == '/api/stream/event':
            while True: self.send(events.get())
        else:
            self.send({'type': 'gameFull', 'white': {'id': 'halberdbot'}, 'black': {'aiLevel': 8}, 'initialFen': 'startpos', 'state': state()})
            while True:
                s = states.get(); self.send(s)
                if s['status'] != 'started': events.put({'type': 'gameFinish', 'game': {'id': 'g1'}}); return
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get('Content-Length', 0))).decode()
        self.head(); self.send({'ok': True})
        if self.path == '/api/challenge/ai':
            result['challenge'] = body; events.put({'type': 'gameStart', 'game': {'id': 'g1'}})
        elif '/move/' in self.path:
            u = self.path.rsplit('/', 1)[1]; board.push_uci(u); moves.append(u); result['bot_moves'] += 1
            if not board.is_game_over() and result['bot_moves'] < 25:
                m = random.choice(list(board.legal_moves)); board.push(m); moves.append(m.uci())
            states.put(state('started' if not board.is_game_over() and result['bot_moves'] < 25 else 'mate' if board.is_checkmate() else 'aborted'))
srv = ThreadingHTTPServer(('127.0.0.1', 8765), H); srv.daemon_threads = True
threading.Thread(target=srv.serve_forever, daemon=True).start()
env = dict(os.environ, LICHESS_TOKEN='x', LICHESS_URL='http://127.0.0.1:8765', CHALLENGE_AI='8', CHALLENGE_TIME='600+5', MOVE_TIME_MS='200', NNUE_FILE=sys.argv[1])
p = subprocess.run(['target/release/lichess'], env=env, timeout=90, capture_output=True, text=True)
print(p.stdout[:700] + "\n...\n" + p.stdout[-400:], p.stderr[-300:]); print(result, 'exit', p.returncode)
sys.exit(0 if p.returncode == 0 and result['bot_moves'] >= 1 else 1)