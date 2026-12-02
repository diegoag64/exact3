import {afterEach, expect} from 'bun:test';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';

const faults = [];
afterEach(() => { expect(faults.splice(0), 'uncaught page errors').toEqual([]); });

export async function observedBrowser(...args) {
  const browser = await suiteBrowser(...args);
  return {...browser, async newPage(...options) {
    const page = await browser.newPage(...options);
    page.on('pageerror', error => faults.push(error.message));
    return page;
  }};
}
