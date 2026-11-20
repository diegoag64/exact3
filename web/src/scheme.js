let schemeNext;
function chooseScheme(value){if(value!=='system'&&value!=='light'&&value!=='dark')throw Error('setScheme expects system, light or dark');if(schemePath.includes(';'))throw Error('setScheme needs a cookie-safe publication path');schemeNext=value;}
function releaseScheme(previous){
  const choice=schemeNext;
  schemeNext=previous;
  if(choice===undefined)return;
  const style=document.documentElement.style,value=choice==='system'?'':choice;
  const unchanged=style.colorScheme===value;
  if(unchanged&&value)return;
  if(!unchanged)style.colorScheme=value;
  try{
    if(unchanged&&!document.cookie.split('; ').some(cookie=>cookie.startsWith(schemeCookie)))return;
    document.cookie=schemeCookie+value+'; Path='+schemePath+'; SameSite=Lax; Max-Age='+(value?31536000:0)+(location.protocol==='https:'?'; Secure':'');
  }
  catch(error){console.error('Cannot keep the scheme',error);}
}
