// A single scalable outline. Four quarter circles, straight edges and an
// overlapping centre keep their curvature and one-pixel rim at every aspect ratio.
const D = 128
const clamp = n => Math.max(0, Math.min(1,n))
const mix = (a,b,p) => a+(b-a)*p
const corners = [[-1,-1],[1,-1],[1,1],[-1,1]]
const translate = (x,y) => 'translate('+x+'px,'+y+'px)'
function pose(el, transform, alpha=1) {
  el.style.transform=transform
  el.style.opacity=alpha
}
export function mount(root, settled) {
  root.innerHTML=`<svg class="skin" aria-hidden="true" width="100%" height="100%">
    <g class="paint">
      ${corners.map(()=>'<path d="M0 0V-1A1 1 0 0 1 1 0Z"/>').join('')}
      <rect width="1" height="1"/><rect width="1" height="1"/>
    </g>
    <g class="rim" fill="none">
      ${corners.map(()=>'<path vector-effect="non-scaling-stroke" d="M0 -1A1 1 0 0 1 1 0"/>').join('')}
      ${corners.map(()=>'<path vector-effect="non-scaling-stroke" d="M0 0H1"/>').join('')}
    </g>
  </svg>
  <button class="orb" data-action="expand" aria-label="展开胶囊"></button>
  <main class="panel"></main>
  <div class="strip"></div>
  <div class="picker" role="listbox" hidden></div>`
  const fills=root.querySelector('.paint').children
  const lines=root.querySelector('.rim').children
  const orb=root.querySelector('.orb'), strip=root.querySelector('.strip'), panel=root.querySelector('.panel')
  let origin={x:0,y:0}, progress=0, target=0, frame, side=null
  function draw() {
    const W=innerWidth,H=innerHeight
    const a=clamp(progress), b=clamp(progress-1), dock=clamp(-progress)
    let x=origin.x*(1-a), y=origin.y*(1-b)
    let w=mix(D,W,a), h=mix(D,H,b)
    if(dock>0) {
      const across=mix(D,12,dock), along=mix(D,52,dock)+16*Math.sin(Math.PI*dock)
      const vertical=side==='left'||side==='right'
      w=vertical?across:along
      h=vertical?along:across
      x+=(D-w)*(vertical?Number(side==='right'):.5)
      y+=(D-h)*(vertical?.5:Number(side==='bottom'))
    }
    const r=Math.min(w/2,h/2,mix(D/2,28,b))
    const cx=x+w/2,cy=y+h/2
    const dx=Math.max(0,w/2-r),dy=Math.max(0,h/2-r)
    const radius=r-.65
    for(const [i,[sx,sy]] of corners.entries()) {
      const t=translate(cx+sx*dx,cy+sy*dy)+' scale('+sx*radius+','+(-sy*radius)+')'
      fills[i].style.transform=t
      lines[i].style.transform=t
      const horiz=i%2===0, len=horiz?dx:dy
      const start=horiz?translate(cx-dx,cy+sy*(h/2-.65)):translate(cx+sx*(w/2-.65),cy-dy)
      lines[4+i].style.transform=start+(horiz?'':' rotate(90deg)')+' scaleX('+2*len+')'
    }
    // Cover the interior joins by a fraction of a pixel. Alpha is applied once
    // to the assembled shape, so these overlaps do not form darker seams.
    fills[4].style.transform=translate(cx-dx-.5,y+.65)+' scale('+(2*dx+1)+','+(h-1.3)+')'
    fills[5].style.transform=translate(x+.65,cy-dy-.5)+' scale('+(w-1.3)+','+(2*dy+1)+')'
    pose(orb,translate(cx-D/2,cy-D/2)+' scale('+(1-.16*a-.5*dock)+')',clamp(1-2.15*a-1.55*dock))
    const scale=clamp(w/W)
    pose(strip,translate(cx-W/2,y+60*b)+' scale('+(scale)+')',clamp((a-.32)/.68))
    pose(panel,translate(0,y)+' scaleY('+h/H+')',clamp((b-.76)/.24))
  }
  function go(next) {
    cancelAnimationFrame(frame)
    target=next
    root.dataset.level=next
    orb.inert=next>0
    strip.inert=next<1
    panel.inert=next!==2
    let start=performance.now(), from=progress
    const reduced=matchMedia('(prefers-reduced-motion: reduce)').matches
    function tick(now) {
      const to=from+Math.max(-1,Math.min(1,target-from))
      const t=reduced||to===from?1:clamp((now-start)/(250*Math.max(.4,Math.abs(to-from))))
      progress=mix(from,to,t*t*(3-2*t))
      draw()
      if(t===1) {
        progress=to
        if(to===target) {
          root.dataset.rest=target
          if(target>=0) side=null
          settled(target)
          return
        }
        start=now
        from=to
      }
      frame=requestAnimationFrame(tick)
    }
    delete root.dataset.rest
    tick(start)
  }
  window.addEventListener('resize',draw)
  return {
    go,
    get level(){return target},
    place(layout) {
      origin=layout
      if(layout.side) {side=layout.side;go(-1)}
      else draw()
    }
  }
}
