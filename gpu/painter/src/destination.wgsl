// Compositing and Blending Level 1's operators in the premultiplied form an
// 8-bit canvas stores (LLP 1187 D5), joined to the painter's shader: the
// separable ones whose arithmetic is integer on 8-bit values, with each
// product divided by 255 and rounded; the others as exact ratios of integers
// rounded half up once (soft light's curve to 1/256 step, the non-separable
// ones to 1/65025), so every executor stores the same byte; coverage
// interpolates between the destination and the result in the same arithmetic.
@group(1) @binding(0) var destination: texture_2d<f32>;
fn covered(v: V) -> f32 {
    if v.origin==0xffffffffu { return 1.; }
    let offset=v.origin+(u32(v.pos.x)-v.left);
    let pitch=textureDimensions(atlas).x;
    return textureLoad(atlas,vec2i(i32(offset%pitch),i32(offset/pitch)),0).r;
}
fn dst(v: V) -> vec4f {
    return textureLoad(destination,vec2i(vec2u(v.pos.xy)%256u),0);
}
fn byte(c: vec4f) -> vec4u { return vec4u(round(clamp(c,vec4f(0),vec4f(1))*255.)); }
fn d255(v: vec4u) -> vec4u { return (v+127u)/255u; }
fn sel(a: vec4u, b: vec4u, c: vec4<bool>) -> vec4u { return select(a,b,c); }
// Separable operators in 8-bit integers; products wrap as 16-bit lanes do.
fn low(m: u32, v: V) -> vec4f {
    let s=byte(v.color); let d=byte(dst(v));
    let sa=vec4u(s.a); let da=vec4u(d.a);
    let isa=255u-sa; let ida=255u-da;
    var r: vec4u;
    switch m {
        case 0u: { r=d255(s*ida+d*isa+s*d); }
        case 1u: { r=d255(s*ida+d*isa+sel(sa*da-2u*(sa-s)*(da-d),2u*s*d,2u*d<=da)); }
        case 2u: { r=s+d-d255(max(s*da,d*sa)); }
        case 3u: { r=s+d-d255(min(s*da,d*sa)); }
        case 6u: { r=d255(s*ida+d*isa+sel(sa*da-2u*(sa-s)*(da-d),2u*s*d,2u*s<=sa)); }
        case 8u: { r=s+d-2u*d255(min(s*da,d*sa)); }
        default: { r=s+d-2u*d255(s*d); }
    }
    r.a=s.a+d255(da*isa).a;
    let c=u32(round(covered(v)*255.));
    return vec4f(d255(d*(255u-c)+r*c))/255.;
}
// The others exactly, in integers, so every executor stores the same byte:
// each channel's result is a ratio n / den of bytes, rounded half up once.
fn rnd(n: u32, den: u32) -> u32 { return (2u*n+den)/(2u*den); }
fn fin(n: u32, den: u32, d: u32, c: u32) -> u32 {
    if c==255u { return rnd(n,den); }
    let r16=(32u*n+den)/(2u*den);
    return (16u*d*(255u-c)+r16*c+2040u)/4080u;
}
// 64-bit integers as (low, high) words, for the ratios below.
fn wide(x: u32) -> vec2u { return vec2u(x,0u); }
fn wadd(a: vec2u, b: vec2u) -> vec2u { let lo=a.x+b.x; return vec2u(lo,a.y+b.y+select(0u,1u,lo<a.x)); }
fn wsub(a: vec2u, b: vec2u) -> vec2u { return vec2u(a.x-b.x,a.y-b.y-select(0u,1u,a.x<b.x)); }
fn wlt(a: vec2u, b: vec2u) -> bool { return a.y<b.y || (a.y==b.y && a.x<b.x); }
fn wmul(a: u32, b: u32) -> vec2u {
    let a0=a&0xffffu; let a1=a>>16u; let b0=b&0xffffu; let b1=b>>16u;
    let p01=a0*b1; let mid=p01+a1*b0; let low=a0*b0; let lo=low+(mid<<16u);
    return vec2u(lo,a1*b1+(mid>>16u)+(select(0u,1u,mid<p01)<<16u)+select(0u,1u,lo<low));
}
fn wmulw(a: vec2u, b: u32) -> vec2u { return wadd(wmul(a.x,b),vec2u(0u,a.y*b)); }
// n / den rounded half up, for a quotient below 2^14.
fn wround(n: vec2u, den: u32) -> u32 {
    var q=0u;
    for (var i=13; i>=0; i--) {
        let t=q|(1u<<u32(i));
        if !wlt(n,wmul(t,den)) { q=t; }
    }
    let r=wsub(n,wmul(q,den));
    return q+select(0u,1u,!wlt(wadd(r,r),wide(den)));
}
fn wfin(n: vec2u, den: u32, d: u32, c: u32) -> u32 {
    if c==255u { return wround(n,den); }
    let r16=wround(wmulw(n,16u),den);
    return (16u*d*(255u-c)+r16*c+2040u)/4080u;
}
// The browser's floating-point source, in 1/256 steps: s and sa are 256
// times a byte, d and da bytes; each returns a byte as n / den.
struct Ratio { n: vec2u, den: u32 }
fn dodge(s: u32, d: u32, sa: u32, da: u32) -> Ratio {
    if d==0u { return Ratio(wide(s*(255u-da)),65280u); }
    if s==sa { return Ratio(wide(255u*s+d*(65280u-sa)),65280u); }
    let k=sa-s; let b=s*(255u-da)+d*(65280u-sa);
    return Ratio(wadd(wmul(sa,min(da*k,d*sa)),wmul(b,k)),65280u*k);
}
fn burn(s: u32, d: u32, sa: u32, da: u32) -> Ratio {
    if d==da { return Ratio(wide(65280u*d+s*(255u-da)),65280u); }
    if s==0u { return Ratio(wide(d*(65280u-sa)),65280u); }
    let b=s*(255u-da)+d*(65280u-sa);
    return Ratio(wadd(wmul(sa,da*s-min(da*s,(da-d)*sa)),wmul(b,s)),65280u*s);
}
fn isqrt(x: u32) -> u32 {
    var r=u32(sqrt(f32(x)));
    if r*r>x { r-=1u; }
    if r*r>x { r-=1u; }
    if (r+1u)*(r+1u)<=x { r+=1u; }
    return r;
}
fn soft(s: u32, d: u32, sa: u32, da: u32) -> Ratio {
    let b=s*(255u-da)+d*(65280u-sa);
    if 2u*s<=sa {
        if da==0u { return Ratio(wide(b),65280u); }
        return Ratio(wadd(wmul(b,da),wmul(d,sa*d+2u*s*(da-d))),65280u*da);
    }
    let k=2u*s-sa;
    if da==0u { return Ratio(wide(b+d*sa),65280u); }
    if 4u*d<=da {
        // da k D(d / da) = k d (16 d^2 - 12 d da + 3 da^2) / da^2
        let p=16u*d*d+3u*da*da-12u*d*da;
        return Ratio(wadd(wmul(b+d*sa,da*da),wmulw(wmul(k,d),p)),65280u*da*da);
    }
    // da k (sqrt(d / da) - d / da) = k (sqrt(d da) - d), the root to 1/256
    return Ratio(wadd(wmul(256u,b+d*sa),wmul(k,isqrt((d*da)<<16u)-256u*d)),16711680u);
}
// a b / c rounded, for a < 2^18, b < 2^17 and c < 2^18.
fn mdiv(a: u32, b: u32, c: u32) -> u32 {
    let hi=(a>>9u)*b; let lo=(a&511u)*b;
    let t=(hi%c)*512u+lo;
    let q=(hi/c)*512u+t/c;
    return q+select(0u,1u,2u*(t%c)>=c);
}
fn sdiv(x: i32, b: i32, c: i32) -> i32 {
    let q=i32(mdiv(u32(abs(x)),u32(max(b,0)),u32(c)));
    return select(q,-q,x<0);
}
// The non-separable results' ties go to the even step, as the browser's
// floating-point luminance lands them.
fn fin_even(n: u32, den: u32, d: u32, c: u32) -> u32 {
    if c!=255u { return fin(n,den,d,c); }
    let q=n/den; let r=2u*(n%den);
    return q+select(select(0u,1u,r>den),q&1u,r==den);
}
fn lum100(c: vec3i) -> i32 { return 30*c.r+59*c.g+11*c.b; }
// Colours in units of 1/65025: a product of two bytes.
fn set_sat(c: vec3u, s: u32) -> vec3u {
    let mn=min(c.r,min(c.g,c.b)); let st=max(c.r,max(c.g,c.b))-mn;
    if st==0u { return vec3u(0); }
    return vec3u(mdiv(c.r-mn,s,st),mdiv(c.g-mn,s,st),mdiv(c.b-mn,s,st));
}
fn div100(v: i32) -> i32 { return select((v-50)/100,(v+50)/100,v>=0); }
// Sets the luminance to l100 / 100, then brings the colour into 0 to a;
// the result in hundredths, exact unless it was brought in.
fn lum_clip(c: vec3u, l100: i32, a: i32) -> vec3i {
    let k=vec3i(c);
    let e=100*k+(l100-lum100(k));
    if min(e.r,min(e.g,e.b))>=0 && max(e.r,max(e.g,e.b))<=100*a { return e; }
    var r=vec3i(div100(e.r),div100(e.g),div100(e.b));
    let l=div100(l100);
    let mn=min(r.r,min(r.g,r.b)); let mx=max(r.r,max(r.g,r.b));
    if mn<0 && l-mn!=0 {
        r=vec3i(l+sdiv(r.r-l,l,l-mn),l+sdiv(r.g-l,l,l-mn),l+sdiv(r.b-l,l,l-mn));
    }
    if mx>a && mx-l!=0 {
        r=vec3i(l+sdiv(r.r-l,a-l,mx-l),l+sdiv(r.g-l,a-l,mx-l),l+sdiv(r.b-l,a-l,mx-l));
    }
    return 100*max(r,vec3i(0));
}
fn high(m: u32, v: V) -> vec4f {
    let d=byte(dst(v)); let da=d.a;
    let c=u32(round(covered(v)*255.));
    if m<10u {
        let s=vec4u(round(clamp(v.color,vec4f(0),vec4f(1))*65280.));
        var out: vec4u;
        for (var i=0; i<3; i++) {
            var r: Ratio;
            switch m {
                case 4u: { r=dodge(s[i],d[i],s.a,da); }
                case 5u: { r=burn(s[i],d[i],s.a,da); }
                default: { r=soft(s[i],d[i],s.a,da); }
            }
            out[i]=wfin(r.n,r.den,d[i],c);
        }
        out.a=wfin(wide(255u*s.a+65280u*da-s.a*da),65280u,da,c);
        return vec4f(out)/255.;
    }
    // The source to a step, half up, for the Porter-Duff terms; its hue,
    // saturation, colour and luminance at 1/65280, the browser's
    // floating-point source, which a step would lose: a near grey's hue.
    let s=vec4u(floor(clamp(v.color,vec4f(0),vec4f(1))*255.+0.5)); let sa=s.a;
    let fine=vec3u(floor(clamp(v.color.rgb,vec3f(0),vec3f(1))*65280.+0.5));
    var n: array<vec2u,3>;
    {
        let sd=max(d.r,max(d.g,d.b))-min(d.r,min(d.g,d.b));
        let fs=max(fine.r,max(fine.g,fine.b))-min(fine.r,min(fine.g,fine.b));
        var t: vec3i;
        let a=i32(sa*da);
        switch m {
            case 10u: { t=lum_clip(set_sat(fine,sd*sa),lum100(vec3i(d.rgb))*i32(sa),a); }
            case 11u: { t=lum_clip(set_sat(d.rgb*sa,(fs*da+128u)/256u),lum100(vec3i(d.rgb))*i32(sa),a); }
            case 12u: { t=lum_clip((fine*da+vec3u(128u))/256u,lum100(vec3i(d.rgb))*i32(sa),a); }
            default: { t=lum_clip(d.rgb*sa,(lum100(vec3i(fine))*i32(da)+128)/256,a); }
        }
        let base=s.rgb*(255u-da)+d.rgb*(255u-sa);
        for (var i=0; i<3; i++) { n[i]=vec2u(100u*base[i]+u32(t[i]),25500u); }
    }
    let alpha=vec2u(255u*(sa+da)-sa*da,255u);
    return vec4f(f32(fin_even(n[0].x,n[0].y,d.r,c)),f32(fin_even(n[1].x,n[1].y,d.g,c)),
                 f32(fin_even(n[2].x,n[2].y,d.b,c)),f32(fin_even(alpha.x,alpha.y,da,c)))/255.;
}
// An unbounded operator's source term over the destination as it was,
// added after the clip's coverage erased it.
fn added(m: u32, v: V) -> vec4f {
    let s=v.color; let d=dst(v);
    var x: vec4f;
    switch m {
        case 0u: { x=s*d.a; }
        case 1u: { x=s*(1.-d.a); }
        case 2u: { x=d*s.a; }
        default: { x=s*(1.-d.a)+d*s.a; }
    }
    return x*covered(v);
}
@fragment fn fs_multiply(v:V) -> @location(0) vec4f { return low(0u,v); }
@fragment fn fs_overlay(v:V) -> @location(0) vec4f { return low(1u,v); }
@fragment fn fs_darken(v:V) -> @location(0) vec4f { return low(2u,v); }
@fragment fn fs_lighten(v:V) -> @location(0) vec4f { return low(3u,v); }
@fragment fn fs_color_dodge(v:V) -> @location(0) vec4f { return high(4u,v); }
@fragment fn fs_color_burn(v:V) -> @location(0) vec4f { return high(5u,v); }
@fragment fn fs_hard_light(v:V) -> @location(0) vec4f { return low(6u,v); }
@fragment fn fs_soft_light(v:V) -> @location(0) vec4f { return high(7u,v); }
@fragment fn fs_difference(v:V) -> @location(0) vec4f { return low(8u,v); }
@fragment fn fs_exclusion(v:V) -> @location(0) vec4f { return low(9u,v); }
@fragment fn fs_hue(v:V) -> @location(0) vec4f { return high(10u,v); }
@fragment fn fs_saturation(v:V) -> @location(0) vec4f { return high(11u,v); }
@fragment fn fs_color(v:V) -> @location(0) vec4f { return high(12u,v); }
@fragment fn fs_luminosity(v:V) -> @location(0) vec4f { return high(13u,v); }
@fragment fn fs_source_in(v:V) -> @location(0) vec4f { return added(0u,v); }
@fragment fn fs_source_out(v:V) -> @location(0) vec4f { return added(1u,v); }
@fragment fn fs_destination_in(v:V) -> @location(0) vec4f { return added(2u,v); }
@fragment fn fs_destination_atop(v:V) -> @location(0) vec4f { return added(3u,v); }
