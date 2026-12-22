// Periodic curves share their sorted [degrees, value] data with the CPU.
fn correction(h:f32, axis:u32)->f32 {
    let info=sys.extra[axis];
    let first=u32(info.x);
    let end=first+u32(info.y);
    var lo=first;
    var hi=end;
    while lo<hi {
        let mid=(lo+hi)/2u;
        if job_data[mid].x<=h {lo=mid+1u;} else {hi=mid;}
    }
    let a=job_data[select(lo, end, lo==first)-1u].xy;
    let b=job_data[select(lo, first, lo==end)].xy;
    let x=a.x-select(0.,360.,lo==first);
    let x2=b.x+select(0.,360.,lo==end);
    let t=(h-x)/(x2-x);
    return a.y+(b.y-a.y)*t*t*(3.-2.*t);
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let c=read_in(p);
    let hi=max(c.r,max(c.g,c.b));
    let lo=min(c.r,min(c.g,c.b));
    let d=hi-lo;
    if d<=1e-8 {return c;}
    let t=clamp((d/max(abs(hi),abs(lo))-0.02)/0.08,0.,1.);
    if t==0. {return c;}
    var h=4.+(c.r-c.g)/d;
    if hi==c.g {h=2.+(c.b-c.r)/d;}
    if hi==c.r {h=(c.g-c.b)/d;}
    h=h*60.;
    if h<0. {h+=360.;}
    let sat=correction(h,1u);
    let shift=correction(h,2u);
    let stops=correction(h,3u);
    if sat==1. && shift==0. && stops==0. {return c;}
    var rgb=c.rgb;
    if shift!=0. {
        var x=h+shift;
        if x<0. {x+=360.;}
        if x>=360. {x-=360.;}
        x=x/60.;
        rgb=d*clamp(vec3<f32>(abs(x-3.)-1.,2.-abs(x-2.),2.-abs(x-4.)),vec3<f32>(0.),vec3<f32>(1.));
    }
    let w=sys.extra[0].xyz;
    let result=(vec3<f32>(dot(w,c.rgb))+sat*(rgb-vec3<f32>(dot(w,rgb))))*exp2(stops);
    return vec4<f32>(c.rgb+(result-c.rgb)*(t*t*(3.-2.*t)),c.a);
}
