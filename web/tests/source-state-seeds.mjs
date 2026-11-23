export const seeds=[
  ['late reply reaches a returned member',"if(entry.status!=='Pending')return entry.status;","if(entry.status!=='Pending'&&entry.status!=='Cancelled')return entry.status;"],
  ['two items share a request','const key=resourceKey(keyValue);','const key="shared";'],
  ['retry restarts the standing item','f.members=order;','if(order.length!==old.length)for(const index of order)resources[index].signature=undefined;f.members=order;'],
];
export function seed(source,from,to){if(source.split(from).length!==2)throw Error('seed hook must match exactly once: '+from);return source.replace(from,to);}
