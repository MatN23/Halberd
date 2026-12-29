"""Calibrate Halberd's internal level against Stockfish UCI_Elo.
usage: calibrate.py TARGET_ELO START_LEVEL [games=40] [probes=1]   (env FASTCHESS, STOCKFISH, MOVETIME=0.1)
Each probe plays paired games and moves the level by the measured Elo gap. Appends to bench/calibration.md."""
import math, os, re, subprocess, sys
target, level = int(sys.argv[1]), int(sys.argv[2])
games = int(sys.argv[3]) if len(sys.argv) > 3 else 40
probes = int(sys.argv[4]) if len(sys.argv) > 4 else 1
fc = os.environ.get('FASTCHESS', '/home/claude/fastchess/fastchess')
sf = os.environ.get('STOCKFISH', '/usr/games/stockfish')
for _ in range(probes):
    cmd = [fc, '-engine', 'cmd=target/release/halberd', 'name=halberd', f'option.InternalLevel={level}',
           '-engine', f'cmd={sf}', 'name=sf', 'option.UCI_LimitStrength=true', f'option.UCI_Elo={target}',
           '-each', f"st={os.environ.get('MOVETIME', '0.1')}", 'timemargin=50', 'option.Hash=16', 'option.Threads=1',
           '-openings', 'file=bench/holdout.epd', 'format=epd', 'order=random', '-srand', str(level), '-rounds', str(games // 2), '-games', '2', '-repeat',
           '-draw', 'movenumber=40', 'movecount=8', 'score=10', '-resign', 'movecount=4', 'score=700', 'twosided=true',
           '-config', 'outname=/tmp/calib.json', '-ratinginterval', '0']
    out = subprocess.run(cmd, capture_output=True, text=True).stdout
    m = re.findall(r'Games: (\d+), Wins: (\d+), Losses: (\d+), Draws: (\d+), Points: ([\d.]+)', out)
    if not m: sys.exit('no result:\n' + out[-800:])
    n, pts = int(m[-1][0]), float(m[-1][4])
    s = min(max(pts / n, 0.03), 0.97)
    diff = -400 * math.log10(1 / s - 1)
    line = f'| {target} | {level} | {n} | {pts / n:.1%} | {diff:+.0f} |'
    print(line, flush=True)
    with open('bench/calibration.md', 'a') as f: f.write(line + '\n')
    level = round(level - 0.7 * diff)
print('next level', level)
