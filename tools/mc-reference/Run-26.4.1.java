import java.nio.file.*;
import java.util.*;
import java.lang.reflect.*;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.players.PlayerList;
import net.minecraft.server.notifications.EmptyNotificationService;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.world.level.storage.LevelStorageSource;
import net.minecraft.world.level.dimension.LevelStem;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.presets.WorldPresets;
import net.minecraft.gametest.framework.GameTestServer;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.block.entity.*;
import net.minecraft.util.Util;

public class Run {
    static Field field(String name)throws Exception{
        var f=MinecraftServer.class.getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }
    public static void main(String[] args) throws Exception {
        var out=System.out;
        try{
            SharedConstants.tryDetectVersion();
            Bootstrap.bootStrap();
            var storage=LevelStorageSource.createDefault(Files.createTempDirectory("world"));
            var access=storage.createAccess("base");
            var packs=ServerPacksSource.createPackRepository(access);
            var server=GameTestServer.create(Thread.currentThread(),access,packs,Optional.empty(),false,1);
            var ctor=Class.forName("net.minecraft.gametest.framework.GameTestServer$1").getDeclaredConstructors()[0];
            ctor.setAccessible(true);
            server.setPlayerList((PlayerList)ctor.newInstance(server,server,server.registries(),access.createPlayerStorage(),new EmptyNotificationService()));
            var worldData=server.getWorldData();
            var worlds=(Map)field("levels").get(server);
            var input=new Scanner(System.in);
            while(input.hasNext()){
                if(!input.next().equals("SEED"))break;
                long seed=input.nextLong();
                input.next();
                int x=input.nextInt(),z=input.nextInt();
                var dims=WorldPresets.createNormalWorldDimensions(server.registryAccess());
                var dim=dims.get(LevelStem.OVERWORLD).get();
                var place=storage.createAccess("seed"+seed);
                field("worldGenSettings").set(server,new WorldGenSettings(new WorldOptions(seed,true,false),dims));
                var level=new ServerLevel(server,Util.backgroundExecutor(),place,worldData.overworldData(),Level.OVERWORLD,dim,List.of(),true);
                if(level.getSeed()!=seed) throw new IllegalStateException();
                worlds.put(Level.OVERWORLD,level);
                var chunk=level.getChunkSource().getChunk(x>>4,z>>4,ChunkStatus.FEATURES,true);
                boolean found=false;
                for(var pos:chunk.getBlockEntitiesPos()){
                    if(pos.getX()!=x || pos.getZ()!=z)continue;
                    var nbt=chunk.getBlockEntityNbtForSaving(pos,server.registryAccess());
                    out.println("RESULT "+seed+" "+pos+" "+nbt);
                    var chest=(ChestBlockEntity)BlockEntity.loadStatic(pos,chunk.getBlockState(pos),nbt,server.registryAccess());
                    chest.setLevel(level);
                    long loot=chest.getLootTableSeed();
                    var items=new TreeMap<String,Integer>();
                    for(int slot=0;slot<27;slot++){
                        var stack=chest.getItem(slot);
                        if(stack.getCount()>0) items.merge(stack.getItem().toString(),stack.getCount(),Integer::sum);
                    }
                    out.println("LOOT "+seed+" "+loot+" "+items);
                    found=true;
                }
                if(!found)out.println("MISSING "+seed);
                level.close();
                place.close();
            }
            out.println("END");
            System.exit(0);
        }catch(Throwable t){t.printStackTrace();System.exit(1);}
    }
}
