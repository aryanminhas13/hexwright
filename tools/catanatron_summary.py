import sys
import json, glob, math
rows = [json.loads(l) for f in glob.glob('' + (sys.argv[1] if len(sys.argv) > 1 else 'benchmarks/catanatron-ab-2v2.jsonl') + '') for l in open(f)]
n = len(rows)
def wilson(k, n, z=1.96):
    if n == 0: return (0, 0)
    p = k / n; d = 1 + z*z/n; c = p + z*z/(2*n); h = z*math.sqrt(p*(1-p)/n + z*z/(4*n*n))
    return ((c-h)/d, (c+h)/d)
wins = {}; vps = {}; seats = {}
for r in rows:
    for p in r['players']:
        b = p['bot']; vps.setdefault(b, []).append(p['vp'])
        won = r['winner'] == p['color']
        wins[b] = wins.get(b, 0) + won
        seats.setdefault((b, p['seat']), [0, 0]); seats[(b, p['seat'])][0] += won; seats[(b, p['seat'])][1] += 1
print(n, 'games, no winner:', sum(r['winner'] is None for r in rows))
for b in wins:
    k = wins[b]; lo, hi = wilson(k, 2*n)
    print(f"{b}: {k} wins of {2*n} seats = {k/(2*n):.1%} per seat [{lo:.1%}-{hi:.1%}], team {k/n:.1%} of games, avg VP {sum(vps[b])/len(vps[b]):.2f}")
for (b, s), (k, m) in sorted(seats.items()):
    print(b, 'seat', s, f"{k}/{m}")
print('avg turns', sum(r['turns'] for r in rows)/max(n,1))
