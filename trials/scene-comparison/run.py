#!/usr/bin/env python3
"""Build and drive just the scene comparison. Outputs stay in this trial."""
import argparse
import json
import os
from pathlib import Path
import plistlib
import shutil
import signal
import time
import subprocess

ROOT = Path(__file__).resolve().parent
os.chdir(ROOT)

def run(*args, **kw):
    print(' '.join(map(str,args)), flush=True)
    return subprocess.run(list(map(str,args)),check=True,**kw)

def build():
    for way in ('scene','projection'):
        run('cargo','build','--release','--target','aarch64-apple-ios-sim','--no-default-features','--features',way)
        out=ROOT/'build'/way
        out.mkdir(parents=True,exist_ok=True)
        shutil.copyfile(ROOT/'target/aarch64-apple-ios-sim/release/libscene_comparison.a',out/'libscene_comparison.a')
        generated=max((ROOT/'target/aarch64-apple-ios-sim/release/build').glob('scene-comparison-*/out/Records.h'),key=lambda p:p.stat().st_mtime).parent
        for name in ('Records.h','Records.swift'):
            shutil.copyfile(generated/name,out/name)
    project()
    run('xcodebuild','-project','Comparison.xcodeproj','-scheme','Comparison','-configuration','Release','-sdk','iphonesimulator','-derivedDataPath','build/xcode','CODE_SIGNING_ALLOWED=NO','build-for-testing')
    for way in ('scene','projection'):
        bundle=ROOT/f'build/xcode/Build/Products/Release-iphonesimulator/{way}.app'
        dest=bundle/'notes'; dest.mkdir(exist_ok=True)
        for name in ('app.contract','app.forma','app.json'):
            shutil.copyfile(ROOT/'../../apps/notes'/name,dest/name)
    # Copy resources after the SDK build; simulator execution permits ad hoc signing.
    for way in ('scene','projection'):
        run('codesign','--force','--sign','-',f'build/xcode/Build/Products/Release-iphonesimulator/{way}.app')

def project():
    objects={}
    def obj(isa,**fields):
        key=f'{len(objects)+1:024X}'
        objects[key]={'isa':isa,**fields}
        return key
    def file(path,typ):
        return obj('PBXFileReference',path=path,sourceTree='SOURCE_ROOT',lastKnownFileType=typ)
    sources=[file('swift/'+n,'sourcecode.swift') for n in ('App.swift','Store.swift','Applier.swift','TrialInputMethod.swift','Smoke.swift')]
    products=[]; targets=[]
    def configs(settings):
        c=obj('XCBuildConfiguration',name='Release',buildSettings=settings)
        return obj('XCConfigurationList',buildConfigurations=[c],defaultConfigurationIsVisible=0,defaultConfigurationName='Release')
    shared={'SDKROOT':'iphonesimulator','IPHONEOS_DEPLOYMENT_TARGET':'18.0','SWIFT_VERSION':'5.0','SWIFT_OPTIMIZATION_LEVEL':'-Osize','SWIFT_COMPILATION_MODE':'wholemodule','CODE_SIGNING_ALLOWED':'NO','TARGETED_DEVICE_FAMILY':'1','ARCHS':'arm64','DEBUG_INFORMATION_FORMAT':'dwarf-with-dsym','GCC_GENERATE_DEBUGGING_SYMBOLS':'YES','ALWAYS_SEARCH_USER_PATHS':'NO'}
    for way in ('scene','projection'):
        prod=obj('PBXFileReference',path=way+'.app',sourceTree='BUILT_PRODUCTS_DIR',explicitFileType='wrapper.application')
        products.append(prod)
        generated=file('build/'+way+'/Records.swift','sourcecode.swift')
        phase=obj('PBXSourcesBuildPhase',buildActionMask=2147483647,files=[obj('PBXBuildFile',fileRef=f) for f in sources+[generated]],runOnlyForDeploymentPostprocessing=0)
        info={'CFBundleIdentifier':'org.exact.trial.'+way,'CFBundleExecutable':way,'CFBundleName':way,'CFBundlePackageType':'APPL','CFBundleVersion':'1','CFBundleShortVersionString':'1.0','LSRequiresIPhoneOS':True,'UIApplicationSceneManifest':{'UIApplicationSupportsMultipleScenes':False},'UILaunchScreen':{},'UISupportedInterfaceOrientations':['UIInterfaceOrientationPortrait']}
        Path('build/'+way+'/Info.plist').write_bytes(plistlib.dumps(info))
        settings={**shared,'PRODUCT_NAME':way,'PRODUCT_BUNDLE_IDENTIFIER':'org.exact.trial.'+way,'INFOPLIST_FILE':'build/'+way+'/Info.plist','SWIFT_OBJC_BRIDGING_HEADER':'swift/Bridge.h','HEADER_SEARCH_PATHS':['$(SRCROOT)/build/'+way], 'SWIFT_ACTIVE_COMPILATION_CONDITIONS':'TESTING'+(' SCENE' if way=='scene' else ''),'OTHER_LDFLAGS':['$(SRCROOT)/build/'+way+'/libscene_comparison.a','-framework','Security','-liconv','-Wl,-dead_strip','-Wl,-map,$(SRCROOT)/build/'+way+'/link.map']}
        targets.append(obj('PBXNativeTarget',name=way,productName=way,productReference=prod,productType='com.apple.product-type.application',buildConfigurationList=configs(settings),buildPhases=[phase],buildRules=[],dependencies=[]))
    testfile=file('swift/ComparisonTests.swift','sourcecode.swift')
    prod=obj('PBXFileReference',path='ComparisonTests.xctest',sourceTree='BUILT_PRODUCTS_DIR',explicitFileType='wrapper.cfbundle')
    products.append(prod)
    phase=obj('PBXSourcesBuildPhase',buildActionMask=2147483647,files=[obj('PBXBuildFile',fileRef=testfile)],runOnlyForDeploymentPostprocessing=0)
    settings={**shared,'PRODUCT_NAME':'ComparisonTests','PRODUCT_BUNDLE_IDENTIFIER':'org.exact.trial.tests','GENERATE_INFOPLIST_FILE':'YES','TEST_TARGET_NAME':'scene','LD_RUNPATH_SEARCH_PATHS':['$(inherited)','@executable_path/Frameworks','@loader_path/Frameworks']}
    test=obj('PBXNativeTarget',name='ComparisonTests',productName='ComparisonTests',productReference=prod,productType='com.apple.product-type.bundle.ui-testing',buildConfigurationList=configs(settings),buildPhases=[phase],buildRules=[],dependencies=[obj('PBXTargetDependency',target=t) for t in targets])
    targets.append(test)
    productgroup=obj('PBXGroup',children=products,name='Products',sourceTree='<group>')
    group=obj('PBXGroup',children=sources+[testfile,productgroup],sourceTree='<group>')
    root=obj('PBXProject',attributes={'LastUpgradeCheck':'2700'},buildConfigurationList=configs(shared),compatibilityVersion='Xcode 14.0',developmentRegion='en',knownRegions=['en','Base'],mainGroup=group,productRefGroup=productgroup,projectDirPath='',projectRoot='',targets=targets)
    def encode(x):
        if isinstance(x,dict):return '{'+''.join(encode(k)+' = '+encode(v)+';\n' for k,v in x.items())+'}'
        if isinstance(x,list):return '('+','.join(encode(v) for v in x)+')'
        return json.dumps(str(x))
    p=Path('Comparison.xcodeproj');p.mkdir(exist_ok=True)
    (p/'project.pbxproj').write_text('// !$*UTF8*$!\n'+encode({'archiveVersion':1,'classes':{},'objectVersion':56,'objects':objects,'rootObject':root}))
    scheme=p/'xcshareddata/xcschemes';scheme.mkdir(parents=True,exist_ok=True)
    refs=''.join(f'<BuildActionEntry buildForTesting="YES" buildForRunning="YES" buildForProfiling="YES" buildForArchiving="YES" buildForAnalyzing="YES"><BuildableReference BuildableIdentifier="primary" BlueprintIdentifier="{t}" BuildableName="{objects[t]["name"]}{".xctest" if t==test else ".app"}" BlueprintName="{objects[t]["name"]}" ReferencedContainer="container:Comparison.xcodeproj"/></BuildActionEntry>' for t in targets)
    (scheme/'Comparison.xcscheme').write_text(f'<?xml version="1.0"?><Scheme version="1.3"><BuildAction parallelizeBuildables="NO" buildImplicitDependencies="YES"><BuildActionEntries>{refs}</BuildActionEntries></BuildAction><TestAction buildConfiguration="Release"><Testables><TestableReference skipped="NO"><BuildableReference BuildableIdentifier="primary" BlueprintIdentifier="{test}" BuildableName="ComparisonTests.xctest" BlueprintName="ComparisonTests" ReferencedContainer="container:Comparison.xcodeproj"/></TestableReference></Testables></TestAction></Scheme>')

def test(device,result):
    run('xcrun','simctl','install',device,'build/xcode/Build/Products/Release-iphonesimulator/projection.app')
    run('xcodebuild','-project','Comparison.xcodeproj','-scheme','Comparison','-configuration','Release','-derivedDataPath','build/xcode','-destination','id='+device,'-destination-timeout','3','-parallel-testing-enabled','NO','-resultBundlePath',result,'CODE_SIGNING_ALLOWED=NO','test-without-building')

def evidence(result):
    verdict=json.loads(subprocess.check_output(['xcrun','xcresulttool','get','test-results','summary','--path',result,'--compact'],text=True))
    if verdict['result'] != 'Passed' or verdict['failedTests'] or verdict['passedTests'] != 2:
        raise SystemExit('comparison is not qualified; inspect the result bundle and rerun both tests')
    output=Path(result).with_suffix('.attachments')
    run('xcrun','xcresulttool','export','attachments','--path',result,'--output-path',output)
    attachments={}
    for test in json.loads((output/'manifest.json').read_text()):
        for entry in test['attachments']:
            name=entry['suggestedHumanReadableName'].split('_0_')[0]
            if name in ('comparison','seed-refusals'):
                attachments[name]=json.loads((output/entry['exportedFileName']).read_text())
    data=attachments['comparison']
    device=verdict['devicesAndConfigurations'][0]['device']
    data.update(qualifiedOutsideProcess=True,failures=[],passedTests=verdict['passedTests'],
        simulator={k:device[k] for k in ('modelName','osVersion','osBuildNumber','architecture')},
        seedRefusals=attachments['seed-refusals'])
    (ROOT/'results'/ (Path(result).stem+'.json')).write_text(json.dumps(data,indent=2,ensure_ascii=False)+'\n')

def smoke(device,seed=False):
    readings=[]
    failures=[]
    for way in ('scene','projection'):
        run('xcrun','simctl','install',device,f'build/xcode/Build/Products/Release-iphonesimulator/{way}.app')
    for i in range(1 if seed else 15):
        for way in ('scene','projection'):
            identifier='org.exact.trial.'+way
            container=subprocess.check_output(['xcrun','simctl','get_app_container',device,identifier,'data'],text=True).strip().splitlines()[-1]
            evidence=Path(container)/'Documents/smoke.json'
            evidence.unlink(missing_ok=True)
            launch=subprocess.check_output(['xcrun','simctl','launch',device,identifier,'--smoke']+(['--seed-intermediate'] if seed else []),text=True)
            pid=int(launch.strip().splitlines()[-1].rsplit(':',1)[1])
            try:
                deadline=time.monotonic()+20
                while not evidence.exists() and time.monotonic()<deadline:time.sleep(0.1)
                if evidence.exists():
                    data=json.loads(evidence.read_text())
                    readings.append({'way':way,'pair':i,**data})
                    failures.extend(f'{way} {i}: {f}' for f in data['failures'])
                else:failures.append(f'{way} {i}: smoke timed out')
            finally:
                # This launch returned this PID; no other process is stopped.
                try:os.kill(pid,signal.SIGTERM)
                except ProcessLookupError:pass
            print(f'{way} pair {i+1}/{1 if seed else 15}: {"FAIL" if failures else "pass"}',flush=True)
    Path('results/seed.json' if seed else 'results/smoke.json').write_text(json.dumps({'qualifiedOutsideProcess':False,'readings':readings,'failures':failures},indent=2)+'\n')
    if failures:raise SystemExit('\n'.join(failures))

if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('action',choices=['build','test','smoke'])
    p.add_argument('--device')
    p.add_argument('--seed',action='store_true')
    p.add_argument('--result',default='build/comparison.xcresult')
    args=p.parse_args()
    if args.action=='build':build()
    else:
        if not args.device:p.error('test needs --device with the dedicated simulator id')
        if args.action=='smoke':smoke(args.device,args.seed)
        else:
            test(args.device,args.result)
            evidence(args.result)
