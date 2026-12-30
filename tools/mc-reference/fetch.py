import hashlib,json,urllib.request as req, pathlib, concurrent.futures
def fetch(info,out):
    data=req.urlopen(info["url"],timeout=30).read()
    print(out,len(data),info.get('size'),info['url'],flush=True)
    assert hashlib.sha1(data).hexdigest()==info['sha1']
    pathlib.Path(out).write_bytes(data)
    return data
def version(v):
    entry=next(i for i in json.load(open('manifest.json'))['versions'] if i['id']==v)
    meta=json.loads(fetch(entry,v+'.json'))
    for name,ext in [('server_mappings','txt'),('server','jar')]:
        if name not in meta["downloads"]: continue
        fetch(meta['downloads'][name],v+'.'+ext)
