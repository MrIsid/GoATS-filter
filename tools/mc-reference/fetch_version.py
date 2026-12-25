exec(open('fetch.py').read().split('with concurrent.futures')[0])
import zipfile,sys
v=sys.argv[1]
version(v)
root=pathlib.Path(v)
root.mkdir(exist_ok=True)
with zipfile.ZipFile(v+'.jar') as z:
    for name in z.namelist():
        if name.startswith('META-INF/') and name.endswith('.jar'):
            dest=root/name.split('/')[-1]
            dest.write_bytes(z.read(name))
