#!/usr/bin/env python3
import os,re,sys,pathlib
root=pathlib.Path(os.environ.get('B43_NEXT_DIR') or pathlib.Path(__file__).resolve().parents[2]/'b43-next')
files=sorted((root/'b43-next').glob('*.[ch]'))+sorted((root/'bcma-next').glob('*.[ch]'))+sorted((root/'include').rglob('*.h'))
want=sys.argv[1:]
for f in files:
    s=f.read_text(errors='replace')
    for name in want:
        for m in re.finditer(r'^[A-Za-z_][^;\n]*\b'+re.escape(name)+r'\s*\([^;]*?\)\s*\n\{', s, re.M):
            # include preceding comment block
            start=m.start()
            pre=s.rfind('\n\n',0,start)
            cstart=pre+2 if pre>=0 else start
            seg=s[cstart:start]
            if not seg.lstrip().startswith(('/*','//','static','void','u','int','bool','const','s')): cstart=start
            i=m.end()-1; d=0
            while i<len(s):
                if s[i]=='{': d+=1
                elif s[i]=='}':
                    d-=1
                    if d==0: break
                i+=1
            print(f'// ==== {f.name}:{s.count(chr(10),0,m.start())+1} {name}')
            print(s[cstart:i+1]); print()
