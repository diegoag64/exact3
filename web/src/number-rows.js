const $numbers=new WeakMap();
function $parsed(row,index){const input=row[index],values=$numbers.get(row),old=values?.get(index);if(old&&old[0]===input)return old[1];const value=$num(input),next=values||new Map();next.set(index,[input,value]);$numbers.set(row,next);return value;}
