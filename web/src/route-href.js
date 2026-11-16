function routeHref(raw){return raw.startsWith('/')&&!raw.startsWith('//')?routeURL(raw).url:raw;}
