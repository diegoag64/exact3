function $dataValue(name,v){if(v===null)return null;if(typeof v==='string'&&!v.includes('\0')||typeof v==='number'||typeof v==='boolean')return String(v);throw Error(name+' needs text, a number or a boolean without NUL');}
function $dataObject(attrs){
  const pairs=Object.entries(attrs);
  // Match NativeProps JSON before the publisher adds the data- prefix.
  let bytes=2,extra=0,comma=0;
  for(const [name,text] of pairs)if(text!==null){
    const keyBytes=name.length-5;
    bytes+=comma+keyBytes+5+text.length;
    comma=1;
    extra+=5*text.length;
  }
  if(bytes+extra<=$dataLimit)return attrs;
  for(const [,text] of pairs)if(text!==null){
    for(let i=0;i<text.length&&bytes<=$dataLimit;i++){
      const c=text.charCodeAt(i);
      if(c<32)bytes+=c===9||c===10||c===13?1:5;
      else if(c===34||c===92||c>=128&&c<2048)bytes++;
      else if(c>=2048){
        bytes+=2;
        if(c>=0xd800&&c<0xdc00&&i+1<text.length){
          const low=text.charCodeAt(i+1);
          if(low>=0xdc00&&low<0xe000)i++;
        }
      }
    }
  }
  if(bytes>$dataLimit)throw Error('Authored data attributes exceed the aggregate byte limit');
  return attrs;
}
