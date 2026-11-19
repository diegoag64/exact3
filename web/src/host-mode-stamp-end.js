  });
  if(old?.entries.length===entries.length&&entries.every((entry,i)=>entry===old.entries[i])){old.rows=rows;return old;}
  return {rows,entries};
}
