import numpy as np, wave, os

def load(p):
    return np.frombuffer(open(p,'rb').read(), dtype='<i2').astype(np.float64)

src = load(r'build-tmp\source.s16le')
out = load(r'build-tmp\relayed.s16le')
print(f'source {src.size} samples ({src.size/16000:.2f}s)  out {out.size} ({out.size/16000:.2f}s)')

# Find the chain delay by cross-correlation over a +/- 600 sample window.
best_lag, best_corr = 0, -1.0
for lag in range(0, 600):
    a = src[:src.size-600]
    b = out[lag:lag+a.size]
    n = np.linalg.norm(a)*np.linalg.norm(b)
    if n == 0: continue
    c = float(np.dot(a,b)/n)
    if c > best_corr: best_corr, best_lag = c, lag
print(f'best lag {best_lag} samples ({best_lag/16:.2f} ms), normalized correlation {best_corr:.4f}')

a = src[:src.size-600]
b = out[best_lag:best_lag+a.size]
g = float(np.dot(a,b)/np.dot(a,a))
resid = b - g*a
snr = 10*np.log10(np.dot(b,b)/np.dot(resid,resid))
print(f'gain {g:.3f}, residual SNR {snr:.1f} dB')

def band_energy(x, lo, hi):
    spec = np.fft.rfft(x*np.hanning(x.size))
    freqs = np.fft.rfftfreq(x.size, 1/16000)
    m = (freqs>=lo)&(freqs<hi)
    return float(np.sum(np.abs(spec[m])**2))

print('\nband energy (share of 0..8k):')
sb, ob = 0.0, 0.0
rows=[]
for lo,hi in [(0,300),(300,1000),(1000,2000),(2000,2700),(2700,4000),(4000,8000)]:
    es, eo = band_energy(a,lo,hi), band_energy(b,lo,hi)
    sb += es; ob += eo
    rows.append((lo,hi,es,eo))
for lo,hi,es,eo in rows:
    print(f'  {lo:5d}-{hi:5d} Hz   source {es/sb*100:5.1f}%   relayed {eo/ob*100:5.1f}%')

# Active-speech level (ignore leading silence)
frame = 320
rms_src = np.array([np.sqrt(np.mean(src[i:i+frame]**2)) for i in range(0, src.size-frame, frame)])
rms_out = np.array([np.sqrt(np.mean(out[i+best_lag:i+best_lag+frame]**2)) for i in range(0, min(src.size-frame, rms_src.size*frame), frame)])
thr = rms_src.max()*0.1
active = rms_src > thr
print(f'\nactive frames {active.sum()}/{rms_src.size}; source rms {src[rms_src.repeat(frame)[:src.size]>0].size if False else np.sqrt(np.mean(src**2)):.0f}, out rms {np.sqrt(np.mean(out**2)):.0f}')

os.makedirs(r'docs\audio', exist_ok=True)
for name, data in [('q1asa-source.wav', src), ('q1asa-relayed-1800km.wav', out)]:
    with wave.open(os.path.join('docs','audio',name), 'wb') as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(16000)
        w.writeframes(np.clip(data,-32768,32767).astype('<i2').tobytes())
    print('wrote docs/audio/'+name)
