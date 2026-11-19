function urlRefuse(reason,detail,fix){throw{reason,detail,fix}}
function urlDecode(text){
  if(/%(?![0-9a-fA-F]{2})/.test(text))urlRefuse('Escape','percent escape','write two hexadecimal digits after every percent sign');
  if(/[^\x21-\x7e]/.test(text))urlRefuse('Syntax','raw URL byte','percent-encode spaces, controls and non-ASCII text');
  try{return decodeURIComponent(text);}catch{urlRefuse('Utf8','escaped bytes','encode valid UTF-8 text');}
}
