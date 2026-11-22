import { expect } from 'bun:test';

export async function fragmentLanding(page, target) {
  await page.evaluate(() => new Promise(done =>
    requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(done)))));
  const at = await page.evaluate(id => {
    const row = document.getElementById(id);
    const list = document.querySelector('[data-testid=list]');
    if (!row) return null;
    const box = row.getBoundingClientRect(), port = list.clientHeight < list.scrollHeight - 1
      ? list.getBoundingClientRect() : { top:0, bottom:innerHeight };
    return box.top < port.bottom && box.bottom > port.top;
  },target);
  expect(at, 'the fragment realizes and lands on its row').toBe(true);
}

export async function fragmentCost(page, size, port, fill, frames) {
  await fill(page,size);
  await frames(page);
  const started = performance.now();
  const id = 'row-'+(size-1);
  await page.evaluate(id=>{location.hash=id;},id);
  await fragmentLanding(page,id);
  const {fragments:reads,fragmentNodes:nodes} = await page.getByTestId('list')
    .evaluate(node=>node.windowRowWork);
  expect(reads,'a fragment discovers each id at most once').toBe(size);
  if(port==='document') {
    // The full row has eight descriptors. The target is its first child.
    expect(nodes,'a fragment visits each descendant at most once').toBe(8*(size-1)+2);
  } else expect(nodes).toBeUndefined();
  console.log(JSON.stringify({operation:'fragment',port,size,reads,nodes,elapsedMs:performance.now()-started}));
}
