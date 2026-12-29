# Brilliant-move test (100 ms/move, 1 thread, 64 MB)
Run: refs.py, engines.py <setups>, scan.py. wac.epd = suites/wac.txt from github.com/krummi/ChessEngine with ids quoted (not redistributed).
Candidate rule (common.py, Stockfish 16 as referee, independent of platform classifications): offers >= 200 cp of material,
within 50 cp of best, score >= -50, best alternative < +500. It flags 10 of 17 well-known brilliancies.

| Setup | Famous (17) | WAC (300) | WAC sacrifices (155) | WAC quiet (110) | Candidates per 300 ordinary positions |
|---|---|---|---|---|---|
| Halberd classical | 6 | 193 | 87 | 76 | 4 |
| Halberd NNUE | 8 | 201 | 96 | 83 | 3 |
| Yours classical | 8 | 232 | 113 | 83 | 6 |
| Yours NNUE | 10 | 261 | 129 | 98 | 3 |

| Match | Engine | Candidates per 100 moves | Games with >= 1 |
|---|---|---|---|
| classical Halberd vs yours NNUE (143 games) | Halberd | 0.91 | 48 |
| | Yours | 1.47 | 67 |
| same-net (92 games) | Halberd | 1.35 | 38 |
| | Yours | 0.72 | 21 |

Caveats: match games are not self-play; opponents and positions differ between matches; yours has BrilliancyBias=30 and an
opening book on by default. Candidates are not human-verified brilliant moves.
