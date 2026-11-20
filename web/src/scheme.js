let schemeNext;
function chooseScheme(value){if(value!=='system'&&value!=='light'&&value!=='dark')throw Error('setScheme expects system, light or dark');schemeNext=value;}
function releaseScheme(){
  if(schemeNext===undefined)return;
  const choice=schemeNext;
  schemeNext=undefined;
  const style=document.documentElement.style,value=choice==='system'?'':choice;
  if(style.colorScheme===value)return;
  style.colorScheme=value;
  try{document.cookie=schemeCookie+choice+'; Path='+schemePath+'; SameSite=Lax; Max-Age=31536000'+(location.protocol==='https:'?'; Secure':'');}
  catch(error){console.error('Cannot keep the scheme',error);}
}
