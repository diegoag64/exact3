import { open } from './page.mjs';
window.checkDisabled = async seed => {
  if (navigator.gpu && await navigator.gpu.requestAdapter()) throw Error('disabled-browser precondition: an adapter is still available');
  let reason;
  try { await open(Object.assign(document.createElement('canvas'), { width: 256, height: 256 })); }
  catch (error) {
    if (error instanceof WebAssembly.RuntimeError) throw error;
    reason = String(error);
  }
  // A seeded binding loses the backend's diagnostic while preserving its refusal.
  if (seed === 'no-webgpu') reason = 'request refused';
  if (!/WebGPU|adapter/i.test(reason ?? '')) throw Error(`No WebGPU must refuse with reason: ${reason}`);
  return reason;
};
