#!/usr/bin/env python3
"""Summarize the declared paired run and the SDK's live-symbol link maps."""
import json
from pathlib import Path
import re
import statistics

ROOT=Path(__file__).resolve().parent

def linked(way):
    objects={}
    totals={'rustTrial':0,'swiftTrial':0,'swiftTestSupport':0,'other':0}
    section=''
    for line in (ROOT/f'build/{way}/link.map').read_text(encoding='latin-1').splitlines():
        if line in ('# Object files:','# Symbols:','# Dead Stripped Symbols:'):section=line
        if section=='# Object files:':
            m=re.match(r'\[\s*(\d+)\] (.+)',line)
            if m:objects[int(m[1])]=m[2]
        if section=='# Symbols:':
            m=re.match(r'0x[0-9A-Fa-f]+\s+0x([0-9A-Fa-f]+)\s+\[\s*(\d+)\]',line)
            if m:
                path=objects[int(m[2])]
                if '/Objects-normal/' in path:
                    key='swiftTestSupport' if path.endswith(('Smoke.o','TrialInputMethod.o')) else 'swiftTrial'
                elif '.a(scene_comparison-' in path:key='rustTrial'
                else:key='other'
                totals[key]+=int(m[1],16)
    if not sum(totals.values()):raise ValueError('link map has no live symbols; provide the SDK link map')
    binary=ROOT/f'build/xcode/Build/Products/Release-iphonesimulator/{way}.app/{way}'
    totals['executableBytes']=binary.stat().st_size
    totals['trialSymbolsBytes']=totals['rustTrial']+totals['swiftTrial']
    return totals

def lines():
    rust=sum(len((ROOT/p).read_text().splitlines()) for p in ('src/lib.rs','build.rs'))
    swift=sum(len((ROOT/'swift'/p).read_text().splitlines()) for p in ('App.swift','Applier.swift'))
    store=(ROOT/'swift/Store.swift').read_text().splitlines()
    def active(way):
        depth=False;enabled=True;out=[]
        for line in store:
            if line=='#if SCENE':depth=True;enabled=way=='scene'
            elif line=='#else' and depth:enabled=not enabled
            elif line=='#endif' and depth:depth=False;enabled=True
            elif enabled:out.append(line)
        return len(out)
    generated=max((ROOT/'target/aarch64-apple-ios-sim/release/build').glob('scene-comparison-*/out/records.rs'),key=lambda p:p.stat().st_mtime)
    return {w:{'rustHandwrittenAndGenerator':rust,'rustGenerated':len(generated.read_text().splitlines()),'swiftHandwritten':swift+active(w),'swiftGenerated':len((ROOT/f'build/{w}/Records.swift').read_text().splitlines())} for w in ('scene','projection')}

def summary(source):
    failures=list(source.get('failures',[]))
    if source.get('qualifiedOutsideProcess') is not True:failures.append('the compiled driver has not qualified this reading')
    readings=source.get('readings',{})
    for way in ('scene','projection'):
        if not isinstance(readings,dict) or len(readings.get(way,[])) != 15:
            failures.append(f'{way}: expected fifteen interleaved readings; rerun the driver')
    if failures:raise ValueError('outside-process qualification missing; '+'; '.join(failures))
    out={}
    for way in ('scene','projection'):
        rows=readings[way]
        out[way]={'pairs':len(rows),'mainMs':{},'retainedBytes':{},'linked':linked(way),'lines':lines()[way]}
        for event in ('row','key','back'):
            samples=[v for r in rows for v in r['samples'][event]]
            out[way]['mainMs'][event]={'count':len(samples),'median':statistics.median(samples),'min':min(samples),'max':max(samples)}
        for screen in ('list','detail'):
            values=[r[screen+'Retained'] for r in rows]
            out[way]['retainedBytes'][screen]={'median':statistics.median(values),'min':min(values),'max':max(values)}
    return {'qualifiedOutsideProcess':True,'simulator':source['simulator'],'method':'Outside-process simulator driver; main callback plus apply, excludes engine queue wait, asynchronous animation and render-server work. Retained model allocations exclude shared engine and UIKit objects. Linked live symbols include inlined dependencies.','failures':source['failures'],'ways':out}

if __name__=='__main__':
    source=json.loads((ROOT/'results/qualification-two.json').read_text())
    result=summary(source)
    (ROOT/'results/measure.json').write_text(json.dumps(result,indent=2)+'\n')
    print(json.dumps(result,indent=2))
    if source['failures']:raise SystemExit('the declared run has failures')
