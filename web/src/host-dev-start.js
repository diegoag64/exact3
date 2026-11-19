// The applied projection is also the revision boundary; unchanged turns publish nothing.
// A held page (the helper's EXACT_SESSION_HOLD_PRESENTATION) applies and never presents.
let hostApplied=0,hostPresented=0,hostStamp=null,hostRows=[],hostInput={},hostReading=false;
for(const kind of ['click','input','popstate'])addEventListener(kind,event=>{hostInput[kind]={trusted:event.isTrusted,serial:(hostInput[kind]?.serial||0)+1};},true);
const hostCommit=commitView;
commitView=()=>{
