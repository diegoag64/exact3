// Compare the serialized fields of changed rows and keep a stamp for retained children.
function hostModeStamp(rows, old, clean){
  if(clean&&old?.rows===rows)return old;
  const entries=rows.map((row,i)=>{
    const before=old?.entries[i];
    if(clean&&before?.row===row)return before;
    const {children,...own}=row, fields=JSON.stringify(own);
    const below=children&&hostModeStamp(children,before?.below,clean);
