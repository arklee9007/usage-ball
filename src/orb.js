// The contour is drawn for the left edge. Every pose has the same cubic
// segments so the browser can interpolate the silhouette.
const circle = [
  [10.2, 10.2], [16, 4.4, 24.1, .6, 33, .6], [50.9, .6, 65.4, 15.1, 65.4, 33],
  [65.4, 50.9, 50.9, 65.4, 33, 65.4], [24.1, 65.4, 16, 61.6, 10.2, 55.8],
  [4.1, 49.7, .6, 41.7, .6, 33], [.6, 24.3, 4.1, 16.3, 10.2, 10.2],
]
const stretch = [
  [-3, 11], [9, 19, 16, 3, 27, 3], [45, 1, 58, 16, 58, 33],
  [58, 50, 45, 65, 27, 63], [16, 63, 9, 47, -3, 55],
  [-5, 55, -6, 44, -6, 33], [-6, 22, -5, 11, -3, 11],
]
const neck = [
  [-3, 13], [4, 18, 9, 13, 16, 14], [28, 15, 36, 22, 36, 33],
  [36, 44, 28, 51, 16, 52], [9, 53, 4, 48, -3, 53],
  [-5, 53, -6, 43, -6, 33], [-6, 23, -5, 13, -3, 13],
]
const strip = [
  [-3, 15], [1, 17, 3, 19, 5, 21], [8, 24, 9, 28, 9, 33],
  [9, 38, 8, 42, 5, 45], [3, 47, 1, 49, -3, 51],
  [-5, 50, -6, 41, -6, 33], [-6, 25, -5, 16, -3, 15],
]
const rebound = [
  [11, 12], [17, 7, 25, 2, 34, 2], [52, 2, 65.4, 15.5, 65.4, 33],
  [65.4, 50.5, 52, 64, 34, 64], [25, 64, 17, 59, 11, 54],
  [5, 48, 2, 41, 2, 33], [2, 25, 5, 18, 11, 12],
]
const direction = {left:[-1,0],right:[1,0],top:[0,-1],bottom:[0,1]}
const orient = {
  left:(x,y)=>[x,y], right:(x,y)=>[66-x,y],
  top:(x,y)=>[y,x], bottom:(x,y)=>[y,66-x],
}
const path = (pose, side = 'left') => 'M'+pose.map((segment)=>{
  const points=[]
  for(let i=0;i<segment.length;i+=2) points.push(...orient[side](segment[i],segment[i+1]))
  return points.map((point)=>Number(point.toFixed(2))).join(' ')
}).join('C')+'Z'
const roundPath = path(circle)

export const glass = `<svg class="orb-glass" viewBox="0 0 66 66" aria-hidden="true">
  <defs>
    <radialGradient id="orb-base" cx="43%" cy="40%" r="65%">
      <stop offset="25%" class="orb-center"/><stop offset="76%" class="orb-middle"/><stop offset="100%" class="orb-edge"/>
    </radialGradient>
    <radialGradient id="orb-shine" cx="29%" cy="5%" r="57%" gradientTransform="translate(0 .0175) scale(1 .65)">
      <stop stop-color="#f3fbff" stop-opacity=".64"/><stop offset="52%" stop-color="#c0e8ff" stop-opacity=".2"/>
      <stop offset="100%" stop-color="#c0e8ff" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="orb-reflection" cx="63%" cy="99%" r="53%" gradientTransform="translate(0 .2772) scale(1 .72)">
      <stop stop-color="#70eeff" stop-opacity=".52"/><stop offset="100%" stop-color="#6cd7ff" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="orb-rim" x1="15%" y1="0%" x2="86%" y2="100%">
      <stop stop-color="#edfaff" stop-opacity=".91"/><stop offset="44%" stop-color="#b9d9ff" stop-opacity=".3"/>
      <stop offset="73%" stop-color="#a5baff" stop-opacity=".43"/><stop offset="100%" stop-color="#b9fdff" stop-opacity=".78"/>
    </linearGradient>
  </defs>
  <path class="orb-contour" d="${roundPath}" fill="url(#orb-base)"/>
  <path class="orb-contour" d="${roundPath}" fill="url(#orb-shine)"/>
  <path class="orb-contour" d="${roundPath}" fill="url(#orb-reflection)"/>
  <path class="orb-contour" d="${roundPath}" fill="none" stroke="url(#orb-rim)" stroke-width=".85"/>
</svg>`

const absorb = [[0,circle,0,1], [.35,stretch,7,.9], [.69,neck,27,0], [1,strip,30,0]]
const release = [[0,strip,30,0], [.32,neck,23,0], [.66,stretch,6,.82], [.86,rebound,-.5,1], [1,circle,0,1]]
let animation = []
let lastSide

export function moveOrb(orb, side, docked) {
  const contours=Array.from(orb.querySelectorAll('.orb-contour'))
  const clip=orb.querySelector('.orb-label-clip')
  const readout=orb.querySelector('.orb-readout')
  const [dx,dy]=direction[side]
  const poses=docked?absorb:release
  const pathValue=pose=>`path("${path(pose,side)}")`
  const transform=travel=>`translate(${dx*travel}px,${dy*travel}px)`
  const [,pose,travel,opacity]=poses.at(-1)
  const fromPath=lastSide===side?getComputedStyle(contours[0]).d:pathValue(circle)
  lastSide=side
  const readoutStyle=getComputedStyle(readout)
  const fromTransform=readoutStyle.transform
  const fromOpacity=readoutStyle.opacity
  animation.forEach(item=>item.cancel())
  animation=[]
  const finalPath=pathValue(pose)
  for(const contour of contours) contour.style.d=finalPath
  clip.style.clipPath=finalPath
  readout.style.transform=transform(travel)
  readout.style.opacity=opacity
  if(matchMedia('(prefers-reduced-motion: reduce)').matches) return Promise.resolve()
  const options={duration:docked?215:245,easing:docked?'cubic-bezier(.32,.06,.45,1)':'cubic-bezier(.21,.61,.4,1)'}
  const paths=poses.map(([offset,shape])=>({offset,d:pathValue(shape)}))
  const labels=poses.map(([offset,,distance,alpha])=>({offset,transform:transform(distance),opacity:alpha}))
  paths[0].d=fromPath
  labels[0].transform=fromTransform
  labels[0].opacity=fromOpacity
  animation=[
    ...contours.map(contour=>contour.animate(paths,options)),
    clip.animate(paths.map(({offset,d})=>({offset,clipPath:d})),options),
    readout.animate(labels,options),
  ]
  return Promise.all(animation.map(item=>item.finished))
}
