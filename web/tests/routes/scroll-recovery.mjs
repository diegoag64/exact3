import assert from 'node:assert/strict';

const pane = (page,id='scroll') => page.evaluate(`[matrix.node('${id}').scrollLeft,matrix.node('${id}').scrollTop]`);
const setPane = (page,id,x,y) => page.evaluate(`matrix.node('${id}').scrollTo(${x},${y})`);
const pressLink = (page,id) => page.evaluate(`void matrix.node('${id}').click()`);

export const recoveryNames = [
  'shorter-pane', 'rows-four-seconds-late', 'move-then-depart', 'freeze-with-queued-frame',
  'recreated-pane', 'native-fragment', 'layout-clamp',
];

export async function scrollRecovery(open, name, {frame, wait, toolbar, click}) {
  return open(async (page,origin) => {
    // The older route is recreated on Back. Both panes initially reach their own samples.
    await pressLink(page,'other');
    assert.equal(await wait(page,"matrix.text('route')==='/other'"),true,'first routed link publishes');
    await frame(page);
    await setPane(page,'scroll',500,500);
    await setPane(page,'scroll-2',70,675);
    assert.deepEqual(await pane(page),[500,500],'the first pane reaches both saved axes');
    assert.deepEqual(await pane(page,'scroll-2'),[70,675],'the second pane reaches its distinct saved pair');

    if (name === 'native-fragment') {
      await pressLink(page,'fragment');
      assert.equal(await wait(page,"location.hash==='#anchor'"),true,'the browser follows the native fragment');
      await setPane(page,'scroll',85,410);
    }
    await pressLink(page,'detail');
    assert.equal(await wait(page,"matrix.text('route')==='/detail'"),true,'departure publishes detail');
    assert.equal(await page.evaluate("!!matrix.node('scroll')"),false,'departure unmounts the pane');
    if (!['recreated-pane','native-fragment'].includes(name)) await click(page,'rows');
    if (name === 'shorter-pane') {
      await page.evaluate(`matrix.short=document.head.appendChild(document.createElement('style'));
        matrix.short.textContent='[data-testid^=scroll]{scrollbar-width:none}[data-testid^=scroll]>:first-child{width:390px!important;min-width:390px!important}';`);
    }
    if (name === 'recreated-pane') {
      await page.evaluate(`matrix.short=document.head.appendChild(document.createElement('style'));
        matrix.short.textContent='[data-testid=scroll-2]{scrollbar-width:none}[data-testid=scroll-2] [data-testid=pane-extent]{height:450px!important;min-height:450px!important}';`);
    }
    await toolbar(page,-1);
    await frame(page);
    assert.equal(await page.evaluate("matrix.text('route')"),'/other','Back mounts the saved route');

    let expected;
    switch (name) {
      case 'shorter-pane':
        assert.deepEqual(await page.evaluate(`(() => {
          const n=matrix.node('scroll');return [n.scrollWidth-n.clientWidth,n.scrollHeight-n.clientHeight];
        })()`),[70,300],'the new layout has shorter bounds on both axes');
        expected = [70,300];
        break;
      case 'rows-four-seconds-late':
        assert.deepEqual(await pane(page),[0,300],'short rows clamp the first attempt');
        await Bun.sleep(4_100);
        await click(page,'rows');
        expected = [500,500];
        break;
      case 'move-then-depart': {
        const point = await page.evaluate(`(() => {
          const b=matrix.node('scroll').getBoundingClientRect();return {x:b.x+20,y:b.y+20};
        })()`);
        await page.call('Input.dispatchMouseEvent',{type:'mouseWheel',...point,deltaX:0,deltaY:-180});
        assert.equal(await wait(page,"matrix.node('scroll').scrollTop===120"),true,'the wheel moves A while B is waiting');
        assert.deepEqual(await pane(page,'scroll-2'),[0,300],'B still lacks its saved extent');
        await pressLink(page,'detail');
        assert.equal(await wait(page,"matrix.text('route')==='/detail'"),true,'the second departure publishes detail');
        await click(page,'rows');
        await toolbar(page,-1);
        expected = [0,120];
        break;
      }
      case 'freeze-with-queued-frame': {
        const token = await page.evaluate('matrix.token');
        await page.evaluate(`(() => {
          const raf=window.requestAnimationFrame;
          window.requestAnimationFrame=function(callback) {
            if (!matrix.queuedRestore&&(/routeScrollEpoch/.test(callback)||callback.name==='routeScrollAttempt')) {
              matrix.queuedRestore=callback;
              return 0;
            }
            return raf.call(window,callback);
          };
        })()`);
        await click(page,'rows');
        assert.equal(await wait(page,'!!matrix.queuedRestore'),true,'ready content queues a restore before freeze');
        assert.notDeepEqual(await pane(page),[500,500],'the queued attempt has not run');
        await page.navigate(origin+'/__outside');
        await toolbar(page,-1);
        assert.equal(await wait(page,`matrix.token===${JSON.stringify(token)}&&matrix.returns.includes(true)`),true,
          'the original document resumes through a persisted pageshow');
        expected = [500,500];
        break;
      }
      case 'recreated-pane':
        assert.deepEqual(await pane(page),[500,500],'A first restores while B remains short');
        assert.deepEqual(await pane(page,'scroll-2'),[70,300],'B cannot reach its saved position yet');
        await page.evaluate("matrix.oldPane=matrix.node('scroll');matrix.oldKey=matrix.oldPane.dataset.k");
        await click(page,'first');
        assert.equal(await page.evaluate('matrix.oldPane.isConnected'),false,'the first pane is removed');
        await click(page,'first');
        assert.equal(await page.evaluate("matrix.node('scroll')!==matrix.oldPane&&matrix.node('scroll').dataset.k===matrix.oldKey"),
          true,'the authored update mounts a different pane at the same key');
        await page.evaluate("matrix.short.remove();matrix.node('scroll-2').firstElementChild.style.height='2401px'");
        expected = [500,500];
        break;
      case 'native-fragment':
        assert.equal(await page.evaluate('location.hash'),'#anchor','Back returns to the fragment entry');
        expected = [85,410];
        break;
      case 'layout-clamp':
        // Give the live pane room to move between the initial clamp and the saved target.
        await page.evaluate(`matrix.node('scroll').addEventListener('scroll',event=>{
          if(event.target.scrollTop===100)matrix.clampedByLayout=true;
        });matrix.node('scroll').firstElementChild.style.cssText='height:250px;min-height:250px'`);
        assert.equal(await wait(page,'!!matrix.clampedByLayout'),true,'layout clamps the live pane before late rows');
        await click(page,'rows');
        expected = [500,500];
        break;
    }
    await frame(page);
    const actual = await pane(page);
    console.info('HISTORY_SCROLL_RECOVERY',JSON.stringify({name,actual,expected}));
    assert.deepEqual(actual,expected,'the saved pane settles after '+name);
    if (name === 'recreated-pane') assert.deepEqual(await pane(page,'scroll-2'),[70,675],'the late second pane also settles');
    if (name === 'move-then-depart') assert.deepEqual(await pane(page,'scroll-2'),[0,300],'the second departure samples B at its live clamp');
    assert.deepEqual(await page.evaluate('matrix.errors'),[],'recovery reports no browser errors');
  },{fixture:'scroll-recovery',cache:name==='freeze-with-queued-frame'});
}
