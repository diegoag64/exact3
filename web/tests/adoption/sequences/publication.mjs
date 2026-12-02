const isText=k=>k==='text'||k==='password';
// A reader only stores its argument. The observer reads each delivery from the slot's
// rendered text, so a page needs no trace of its own in a reader. `readers` replaces a
// reader's body, `attrs` adds to a control's attributes, `when` puts it in a conditional
// region, `around` in an element, `options` puts a select's last option in a conditional
// region, and `away` adds nodes to the other route's arm. `twins` draws the first control
// once in a region repeated over two items, so the page's two fields are one control.
export function source({controls,actions,large,bindings=[],writes={},derive,normalizes={},press,reads,repeat,owned,
  state=[],readers={},attrs={},when={},around={},options={},away,twins}) {
  const root={state:['  state calls = ""',...state],handlers:[],nodes:[]},{handlers}=root;
  // An owned control keeps its state, reader and nodes in a child component under a keyed
  // item, which owns the slot. A child placed once has its state lifted to a root slot.
  const own={state:[],handlers:[],nodes:[]};
  const slot=i=>'v'+(typeof bindings[i]==='number'?bindings[i]:i);
  if(derive!==undefined)root.state.push('  derive displayed = '+slot(derive));
  const submit=actions.includes('submit')?controls.findIndex(([k])=>isText(k)):-1;
  for (const [i,[k,reader]] of controls.entries()) {
    if(twins&&i)continue;
    const check=k==='checkbox'||k==='label',range=k==='range',select=k==='select';
    const type=check?'bool':range?'number':'string';
    const {state,handlers,nodes}=owned===i?own:root;
    state.push('  state v'+i+' = '+(check?'false':range?'1':'"a"'));
    // A text field is read at input, or only by `change` where the draw says so.
    const read=reader?' '+(select||check||reader==='change'?'change':'input')+'=edit'+i:'';
    if (reader) handlers.push('  action edit'+i+'(v: '+type+')',...(readers[i]??['    '+slot(i)+' = '+(normalizes[i]??'v')]),
      ...(writes['edit'+i]??[]));
    const field=select?'select':check?'input type="checkbox"':range?'input type="range" min=0 max=2':
      'input type="'+k+'"';
    // The slot display is independent of the platform property.
    nodes.push('      text `${'+slot(i)+'}` testId="m'+i+'"',
      '      '+field+' '+(check?'checked':'value')+'='+(typeof bindings[i]==='string'?bindings[i]:slot(i))+read+(press===i?' press=tapAct':'')+(submit===i?' submit=submitAct':'')+
      ' aria-label="Field '+i+'" testId="f'+i+'"'+(attrs[i]?' '+attrs[i]:''));
    if(twins){
      const rows=nodes.splice(-2).map(line=>'  '+line.replace(/testId="([mf])0"/,'testId=`$1${item}`'));
      nodes.push('      for item in [0, 1] key=item',...rows);
    }
    for(const [region,line] of [[when,'if '],[around,'column ']])if(region[i]){
      const input=nodes.pop();
      nodes.push('      '+line+region[i],'  '+input);
    }
    if(repeat===i){
      const input=nodes.pop();
      nodes.push('      for item in [0] key=item','  '+input);
    }
    if(k==='label'){
      const input=nodes.pop();
      nodes.push('      column testId="l'+i+'"','  '+input);
    }
    if(select) for(const v of ['a','b','c']){
      if(v==='c'&&options[i])nodes.push('        if '+options[i],'          option "c" value="c"');
      else nodes.push('        option "'+v+'" value="'+v+'"');
    }
  }
  const slots=(reads??controls.flatMap(([,reader],i)=>reader?[i]:[])).map(i=>'${'+(derive===i?'displayed':slot(i))+'}').join(',');
  for (const name of [...actions,...(press===undefined?[]:['tap'])]) {
    handlers.push('  action '+name+'Act','    calls = calls + `'+name+'='+slots+';`');
    handlers.push(...(writes[name]??[]));
    if(name==='tap')continue;
    if(name==='clear') {
      const i=controls.findIndex(([k,r])=>isText(k)&&r);
      if(i>=0)handlers.push('    v'+i+' = ""');
    }
    if(name==='submit')root.nodes.push('      button "Submit" testId="sender"');
    else root.nodes.push('      button "'+name+'" press='+name+'Act testId="'+name+'"');
  }
  return 'routes nav\n  tab start "/" render=request\n  tab away "/away" render=request\n  notfound render=request\n'+
    (large?'source fetchRows(id: number) as shape number[]\n  url "https://rows.example/list/{id}"\n':'')+
    'component App\n'+(large?'  resource rows = fetchRows(0) as shape number[] else empty()\n':'')+
    [...root.state,...handlers,'  action follow(url: string)','    nav = go(nav, url)','  view',
      '    main navigationKey=`${top(nav).id}` navigate=follow','      link href="/away"','        text "Away"',
      '      text calls testId="calls"',...(own.nodes.length?['      for item in [0] key=item','        Own()']:[]),...root.nodes].join('\n')+'\n'+
    (large?'      text `${rows.length}`\n':'')+
    (large||away?'      if top(nav).name == "away"\n'+(away??[]).map(line=>'        '+line+'\n').join('')+(large?'        text "."\n'.repeat(1200):''):'')+
    (own.nodes.length?['component Own',...own.state,...own.handlers,'  view','    column',...own.nodes].join('\n')+'\n':'');
}
