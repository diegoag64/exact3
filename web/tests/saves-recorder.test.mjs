import {test,expect} from 'bun:test';
import {Recorder} from './recorder.mjs';
import awaited from './saves-awaited.json';

test('saves slow recorder waits for the server event',async()=>{
  const recorder=new Recorder();let recorded=false;
  const recording=new Promise(resolve=>setImmediate(()=>{recorded=true;recorder.changed();resolve();}));
  let refused=false;
  try{await recorder.wait(()=>recorded,'slow recorder');expect(recorded).toBe(true);}catch{refused=true;}
  await recording;
  expect(refused).toBe(awaited.includes('slow-recorder'));
});
