"""Trade statistics from tools/mlc_trades.py output.

Usage: python3 tools/mlc_trade_stats.py trades.jsonl
"""
import collections
import json
import sys

rows = [json.loads(l) for l in open(sys.argv[1] if len(sys.argv) > 1 else "trades.jsonl")]
R={1:'L',2:'B',3:'W',4:'G',5:'O'}
COST={'road':{1:1,2:1},'settlement':{1:1,2:1,3:1,4:1},'city':{4:2,5:3},'dev':{3:1,4:1,5:1}}
def can(h,c): return all(h.get(str(r),0)>=n for r,n in c.items())
def builds(h): return [k for k,c in COST.items() if can(h,c)]
def after(h,give,want):
    h=dict(h)
    for r in give: h[str(r)]=h.get(str(r),0)-1
    for r in want: h[str(r)]=h.get(str(r),0)+1
    return h
trades=[r for r in rows if r['kind']=='trade']; offers=[r for r in rows if r['kind']=='offer']; counters=[r for r in rows if r['kind']=='counter']
print('offers',len(offers),'counters',len(counters),'trades',len(trades), 'games',len({r['game'] for r in rows}))
print('trades per game', len(trades)/23)
# ratio from the turn player's side
ratio=collections.Counter(); onturn=0
for t in trades:
    a=t['from']; tp=t['turn_player']
    me_turn = a==tp
    onturn+=me_turn
    g,w=len(t['give']),len(t['want'])
    if not me_turn: g,w=w,g
    ratio[(g,w)]+=1
print('completed trades where offerer is turn player', onturn, '/', len(trades))
print('turn player gives:gets', ratio.most_common(10))
# immediate build enabled
en=0; en_new=0
for t in trades:
    tp=t['turn_player']; a=t['from']; b=t['to']
    give,want=(t['give'],t['want']) if a==tp else (t['want'],t['give'])
    h=t['hands'][str(tp)]
    if h=={} : continue
    b0=set(builds(h)); b1=set(builds(after(h,give,want)))
    en+= bool(b1-b0)
print('turn player can build something new right after trade:', en, '/', len(trades))
# partner vp vs leader
lead=0; partner_rank=collections.Counter(); leader_turn=0
for t in trades:
    tp=t['turn_player']; other=t['to'] if t['from']==tp else t['from']
    vps=t['vp']; mx=max(vps.values())
    others=sorted((v for c,v in vps.items() if c!=str(tp)), reverse=True)
    rank=others.index(vps[str(other)])
    partner_rank[rank]+=1
    leader_turn+= vps[str(tp)]==mx and list(vps.values()).count(mx)==1
print('partner rank among other three by VP (0=highest):', sorted(partner_rank.items()))
print('trades where turn player is sole VP leader:', leader_turn)
# trading near the end
byvp=collections.Counter()
for t in trades:
    tp=t['turn_player']; byvp[t['vp'][str(tp)]]+=1
print('turn player VP at trade time:', sorted(byvp.items()))
# offer success: fraction of offers followed by a trade same turn same giver
gp=collections.Counter()
for r in rows: gp[(r['game'],r['turn'],r['kind'])]+=1
print('turns with offers', sum(1 for k in gp if k[2]=='offer'), 'turns with trades', sum(1 for k in gp if k[2]=='trade'))
# resources demanded / supplied
want=collections.Counter(); give=collections.Counter()
for t in trades:
    tp=t['turn_player']
    g,w=(t['give'],t['want']) if t['from']==tp else (t['want'],t['give'])
    for r in g: give[R[r]]+=1
    for r in w: want[R[r]]+=1
print('turn player receives', want.most_common()); print('turn player gives', give.most_common())
# leader excluded? trades where partner is sole leader
pl=0
for t in trades:
    tp=t['turn_player']; other=t['to'] if t['from']==tp else t['from']; vps=t['vp']; mx=max(vps.values())
    pl+= vps[str(other)]==mx and list(vps.values()).count(mx)==1
print('trades where the partner is the sole VP leader:', pl)
# what fraction of trades within a turn by turn number buckets
tb=collections.Counter(t['turn']//10*10 for t in trades); print('trades by turn bucket', sorted(tb.items()))
# Market values: v such that what the turn player gives ~ what they get.
import math
v={r:1.0 for r in R}
data=[]
for t in trades:
    data.append((t['give'],t['want']))
def loss(v):
    s=0
    for g,w in data:
        a=sum(v[r] for r in g); b=sum(v[r] for r in w)
        s+=math.log(a/b)**2
    return s
for it in range(3000):
    for r in R:
        if r==5: continue
        for d in (1.01,0.99):
            nv=dict(v); nv[r]*=d
            if loss(nv)<loss(v): v=nv
print('market values (ore=1):', {R[r]:round(x,2) for r,x in v.items()})
res=[sum(v[r] for r in w)/sum(v[r] for r in g) for g,w in data]
res.sort(); print('turn player value gained ratio median', round(res[len(res)//2],2), 'p25', round(res[len(res)//4],2), 'p75', round(res[3*len(res)//4],2))
# simple pairs 1 A for k B
pair=collections.Counter()
for g,w in data:
    if len(set(g))==1 and len(set(w))==1: pair[(R[g[0]],len(g),R[w[0]],len(w))]+=1
print(pair.most_common(25))
# offers that did not complete: compare 
print('---- why partners give more')
def tot(h): return sum(h.values())
groups=collections.defaultdict(list)
for t in trades:
    tp=str(t['turn_player']); other=str(t['to'])
    g,w=len(t['give']),len(t['want'])
    key='turn gets more' if w>g else ('even' if w==g else 'turn gives more')
    ph=t['hands'][other]; th=t['hands'][tp]
    ph_after=after(ph,t['want'],t['give'])
    groups[key].append((tot(ph), tot(th), bool(set(builds(ph_after))-set(builds(ph))), t['vp'][other]-t['vp'][tp]))
for k,v in groups.items():
    n=len(v)
    print(k, n, 'partner hand avg %.1f' % (sum(x[0] for x in v)/n), 'partner >7: %.0f%%' % (100*sum(x[0]>7 for x in v)/n),
          'turn hand avg %.1f' % (sum(x[1] for x in v)/n), 'partner can build new after: %.0f%%' % (100*sum(x[2] for x in v)/n),
          'partner VP - turn VP avg %.2f' % (sum(x[3] for x in v)/n))
# Partners: how many partners accepted ... the chosen partner vs others
