import sys,re
def read(v):
    classes={}
    for line in open(v+'.txt'):
        if line.startswith('#'):continue
        if not line.startswith(' '):
            name,obf=line.strip().strip(':').split(' -> ')
            key=name.split('.')[-1]
            data=[]
            classes[key]=[obf,data]
        else:data.append(line.strip())
    return classes
if __name__=='__main__':
    classes=read(sys.argv[1])
    for key in sys.argv[2:]:
        key,pat=key.split(':',1)
        if key not in classes:print(key,'absent');continue
        print(key,classes[key][0])
        for line in classes[key][1]:
            if re.search(pat,line):print(re.sub(r'(?:\w+\.)+(\w+)',r'\1',line))
