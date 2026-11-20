import assert from 'node:assert/strict';
import {once} from '../support/differential.mjs';

const legacy = html => once(html,'<head>',`<head><script>
navigation.updateCurrentEntry({state:{host:true,visitState:['old publication']}});
</script>`);

const compatible = html => once(html,'<head>',`<head><script>
const entry = navigation.currentEntry, state = entry.getState();
if (state?.scope) navigation.updateCurrentEntry({state:{...state,host:true,visitState:['old publication']}});
</script>`);

async function privateStamp(page, omit) {
  const record = await page.evaluate('navigation.currentEntry.getState()');
  assert.equal(record.host,true,'stamping keeps another script’s field');
  assert.ok(!record.visitState?.includes('old publication'),'the previous visit value is cleared');
  if (omit) assert.equal(Object.hasOwn(record,'visitState'),false,'a private-only stamp writes no visit field');
}

const editFromEntryListener = html => once(html,'<head>',`<head><script>
navigation.addEventListener('currententrychange',()=>{
  if(!window.editOnEntryWrite)return;
  window.editOnEntryWrite=false;
  matrix.node('increment').click();
  matrix.node('root').click();
});
</script>`);

async function hostStamp(page) {
  const after = await page.evaluate(`(()=>{
    window.editOnEntryWrite=true;
    navigation.updateCurrentEntry({state:{...navigation.currentEntry.getState(),extra:'host field'}});
    return [navigation.currentEntry.getState().extra,matrix.text('value')];
  })()`);
  assert.deepEqual(after,['host field','1'],'a rare write merges the live browser state');
}

async function privateLink({page}, wait) {
  await page.evaluate("matrix.node('private-field').focus()");
  await page.call('Input.insertText',{text:'outgoing visit'});
  assert.equal(await page.evaluate("matrix.node('private-field').value"),'outgoing visit','trusted input reaches the field');
  await page.evaluate("matrix.node('private-link').click()");
  assert.equal(await wait(page,"matrix.text('private-url')==='/items/a'"),true,'the intercepted link reaches the next visit');
  assert.equal(await page.evaluate("matrix.node('private-field').value"),'outgoing visit','an intercepted link preserves a private root slot');
}

export function stampTests(test,run,mode,wait,deadline) {
  test(`history commits private-only intercepted link/${mode}`,
    ()=>run(context=>privateLink(context,wait),mode,{fixture:'private'}),deadline);
  test(`history commits clears a previous visit field/${mode}`,
    ()=>run(({page})=>privateStamp(page,false),mode,{fixture:'private',seed:legacy}),deadline);
  test(`history commits writes no private visit field/${mode}`,
    ()=>run(async ({page})=>{await page.reload();await privateStamp(page,true);},mode,{fixture:'private',seed:compatible}),deadline);
  test(`history commits private visit field seed/${mode}`,async()=>{
    const seed = html => once(compatible(html),'delete state.visitState;','');
    await assert.rejects(()=>run(async ({page})=>{await page.reload();await privateStamp(page,true);},mode,{fixture:'private',seed}),
      error=>error.code==='ERR_ASSERTION'&&error.message.startsWith('the previous visit value is cleared'));
  },deadline);
  test(`history commits merges live entry state/${mode}`,
    ()=>run(({page})=>hostStamp(page),mode,{fixture:'scalar-pop',seed:editFromEntryListener}),deadline);
  test(`history commits merges live entry state seed/${mode}`,async()=>{
    const seed = html => once(editFromEntryListener(html),'published?(record=readRecord()):current()','current()');
    await assert.rejects(()=>run(({page})=>hostStamp(page),mode,{fixture:'scalar-pop',seed}),
      error=>error.code==='ERR_ASSERTION'&&error.message.startsWith('a rare write merges the live browser state'));
  },deadline);
}
