from look import *
import os,pathlib,subprocess
v=sys.argv[1]
c=read(v)
def replace(m):
    name,fn=m.groups()
    if not fn:return c[name][0]
    opts=[s.split(' -> ')[1] for s in c[name][1] if re.search(' '+fn+r'(?:\(| -> )',s)]
    if not opts:raise Exception(m.group(0))
    if len(set(opts))>1: print(name,fn,opts)
    return opts[-1] if fn in ('registries','defaultBlockState','dimensions') else opts[0]
t=open('Run.template').read()
if v=='1.19.2':
    t=t.replace('@ServerPacksSource.@ServerPacksSource:createPackRepository(access)','new @PackRepository(@PackType.@PackType:SERVER_DATA,new @ServerPacksSource())')
    t=t.replace('server.@MinecraftServer:registries()', 'server.@MinecraftServer:registryAccess()')
    t=re.sub(r'var dim=.*','var settings=@WorldPresets.@WorldPresets:createNormalWorldFromPreset(server.@MinecraftServer:registryAccess(),seed,true,false); var dim=settings.@WorldGenSettings:dimensions().@Registry:getOrThrow(@LevelStem.@LevelStem:OVERWORLD);',t)
    t=re.sub(r'field\(@PrimaryLevelData.*','field(@PrimaryLevelData.class,"@PrimaryLevelData:worldGenSettings").set(worldData,settings);',t)
if v.startswith('1.18'):
    t=t.replace('@ServerPacksSource.@ServerPacksSource:createPackRepository(access)','new @PackRepository(@PackType.@PackType:SERVER_DATA,new @ServerPacksSource())')
    t=t.replace('server.@MinecraftServer:registries()', 'server.@MinecraftServer:registryAccess()')
    t=re.sub(r'var dim=.*','var settings=worldData.@WorldData:worldGenSettings(); var dim=settings.@WorldGenSettings:dimensions().@Registry:getOrThrow(@LevelStem.@LevelStem:OVERWORLD).@LevelStem:typeHolder();',t)
    t=re.sub(r'field\(@PrimaryLevelData.*','field(@WorldGenSettings.class,"@WorldGenSettings:seed").set(settings,seed); field(@WorldGenSettings.class,"@WorldGenSettings:generateFeatures").set(settings,true);',t)
    t=t.replace('dim,progress,false','dim,progress,@WorldGenSettings.@WorldGenSettings:makeDefaultOverworld(server.@MinecraftServer:registryAccess(),seed),false').replace('List.of(),true,null','List.of(),true')
if v.startswith('1.19'): t=t.replace('List.of(),true,null','List.of(),true')
t=re.sub(r'@([\w$]+)(?::(\w+))?',replace,t)
pathlib.Path(v+'/Run.java').write_text(t)
subprocess.run(['javac','-proc:none','-cp','*','Run.java'],cwd=v,check=True)
