// A single scalable outline. Four quarter circles, straight edges and an
// overlapping centre keep their curvature and one-pixel rim at every aspect ratio.
const D = 92
const clamp = n => Math.max(0, Math.min(1,n))
const mix = (a,b,p) => a+(b-a)*p
const corners = [[-1,-1],[1,-1],[1,1],[-1,1]]
const translate = (x,y) => 'translate('+x+'px,'+y+'px)'
function pose(el, transform, alpha=1) {
  el.style.transform=transform
  el.style.opacity=alpha
}
export function mount(root, resize) {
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
  let W=688, H=500, progress=0, target=0, frame, side=null, pending=Promise.resolve(), animation=0
  let fold=0
  let opensLeft=true, offset=[0,0], menuOffset=452
  const paint=()=>new Promise(resolve=>requestAnimationFrame(resolve))
  function draw() {
    const a=clamp(progress), b=clamp(progress-1), dock=clamp(-progress)
    let x=0, y=0
    // Follow the actual WebView bounds when Windows coalesces resize messages.
    let w=mix(D,W,a), h=mix(D,H,b)
    if(resize) {
      w=Math.min(w,innerWidth)
      h=Math.min(h,innerHeight)
    }
    // Coordinates are relative to the largest stage in this transition.
    const dx0=resize?offset[0]:0
    const dy0=resize?offset[1]:0
    x=dx0*(1-a)
    y=dy0*(1-b)
    if(fold>0) {
      const height=mix(h,12,fold)
      if(side==='bottom')y+=h-height
      h=height
    }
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
    pose(orb,translate(dock?cx-D/2:dx0,dock?cy-D/2:dy0)+' scale('+(1-.16*a-.5*dock)+')',clamp(1-2.15*a-1.55*dock))
    pose(strip,translate(0,y+60*b),clamp((a-.32)/.68)*clamp(1-3*fold))
    strip.style.clipPath=a>=1?'none':'inset(0 '+Math.max(0,W-x-w)+'px 0 '+x+'px round 46px)'
    pose(panel,translate(0,y)+' scaleY('+h/H+')',clamp((b-.76)/.24)*clamp(1-3*fold))
  }
  function go(next) {
    cancelAnimationFrame(frame)
    const id=++animation
    const canvas=Math.max(next,Math.ceil(progress),0)
    // Fold vertically in the current stage. Keep the ordinary morph at rest.
    const folding=next===-1 && progress>=1
    const startFold=fold
    const endFold=folding?1:0
    const destination=folding?progress:next
    target=next
    root.dataset.level=next
    orb.inert=next>0
    strip.inert=next<1
    panel.inert=next!==2
    let last=0, elapsed=0, from=progress
    const reduced=matchMedia('(prefers-reduced-motion: reduce)').matches
    async function tick(now) {
      const to=destination>from?Math.min(destination,Math.floor(from)+1):Math.max(destination,Math.ceil(from)-1)
      // A delayed callback must not skip the middle of the morph.
      elapsed+=Math.min(32,Math.max(0,now-last))
      last=now
      const distance=Math.max(Math.abs(endFold-startFold),Math.abs(to-from))
      const t=reduced||!distance?1:clamp(elapsed/(250*Math.max(.4,distance)))
      fold=mix(startFold,endFold,t*t*(3-2*t))
      progress=t===1?to:mix(from,to,t*t*(3-2*t))
      draw()
      if(t===1) {
        progress=to
        if(to===destination) {
          if(resize) {
            if(canvas>target) {
              await paint()
              await paint()
              if(id!==animation)return
            }
            pending=pending.then(()=>resize(folding?-2:next)).catch(console.error)
            await pending
            if(id!==animation)return
            await paint()
            if(id!==animation)return
          }
          root.dataset.rest=target
          root.dispatchEvent(new Event("settled"))
          return
        }
        elapsed=0
        from=to
      }
      frame=requestAnimationFrame(tick)
    }
    delete root.dataset.rest
    async function begin() {
      if(resize && canvas>0) {
        pending=pending.then(()=>resize(canvas)).catch(console.error)
        await pending
        if(id!==animation)return
        await paint()
        if(id!==animation)return
      }
      last=performance.now()
      tick(last)
    }
    void begin()
  }
  window.addEventListener('resize',draw)
  return {
    go,
    get level(){return target},
    get width(){return W},
    get height(){return H},
    get opensLeft(){return opensLeft},
    get origin(){return resize?offset:[0,0]},
    get menuOffset(){return menuOffset},
    get layout(){return {width:W,height:H,side,opens_left:opensLeft,offset,menu_offset:menuOffset}},
    place(layout) {
      opensLeft=layout.opens_left??true
      offset=layout.offset??[opensLeft?layout.width-D:0,0]
      menuOffset=layout.menu_offset??(opensLeft?452:0)
      side=layout.side
      W=layout.width
      H=layout.height
      root.style.setProperty('--width',W+'px')
      root.style.setProperty('--height',H+'px')
      draw()
    }
  }
}
