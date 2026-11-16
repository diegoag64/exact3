function finite(value,name){if(typeof value==='number'&&!Number.isFinite(value))throw Error('NonFiniteValue { name: '+JSON.stringify(name)+' }');return value;}
