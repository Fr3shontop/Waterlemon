import java.io.PrintWriter;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.StringJoiner;
import java.util.function.Predicate;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.Registry;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.tags.FluidTags;
import net.minecraft.tags.TagLoader;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.LevelReader;
import net.minecraft.world.level.ScheduledTickAccess;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.FallingBlock;
import net.minecraft.world.level.block.FenceBlock;
import net.minecraft.world.level.block.IronBarsBlock;
import net.minecraft.world.level.block.SupportType;
import net.minecraft.world.level.block.WallBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.phys.shapes.Shapes;

/**
 * Asks the official 26.3 server for facts about blocks that its reports do not contain. Prints
 * them as JSON into the file that is given as the argument.
 */
public class Facts {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        // The height maps depend on tags.
        var pack = ServerPacksSource.createVanillaPackSource().fullResources();
        try (var resources = new MultiPackResourceManager(PackType.SERVER_DATA, List.of(pack))) {
            var registries = RegistryLayer.createRegistryAccess().getLayer(RegistryLayer.STATIC);
            TagLoader.loadTagsForExistingRegistries(resources, registries).forEach(Registry.PendingTags::apply);
        }

        var shapes = new LinkedHashMap<String, Integer>();
        var faces = new LinkedHashMap<String, Integer>();
        var neighbors = new LinkedHashMap<String, Integer>();
        var allStates = new BlockState[Block.BLOCK_STATE_REGISTRY.size()];
        for (int id = 0; id < allStates.length; id++) {
            allStates[id] = Block.stateById(id);
        }
        // Takes the most time by far.
        var supports = Arrays.stream(allStates).parallel()
                .map(state -> supports(state, allStates)).toArray(String[]::new);

        var states = new ArrayList<String>();
        for (int id = 0; id < allStates.length; id++) {
            var supportIndex = supports[id] == null
                    ? null : neighbors.computeIfAbsent(supports[id], key -> neighbors.size());
            states.add(state(allStates[id], shapes, faces, supportIndex));
        }
        var blocks = new ArrayList<String>();
        for (Block block : BuiltInRegistries.BLOCK) {
            var connections = connections(block.defaultBlockState(), allStates);
            var connectionIndex = connections == null
                    ? null : neighbors.computeIfAbsent(connections, key -> neighbors.size());
            blocks.add(block(block, connectionIndex));
        }
        try (var out = new PrintWriter(Path.of(args[0]).toFile(), "UTF-8")) {
            out.print("{\"shapes\":[" + String.join(",\n", shapes.keySet()));
            out.print("],\n\"faces\":[" + String.join(",\n", faces.keySet()));
            out.print("],\n\"neighbors\":[" + String.join(",\n", neighbors.keySet()));
            out.print("],\n\"states\":[" + String.join(",\n", states));
            out.print("],\n\"blocks\":[" + String.join(",\n", blocks) + "]}\n");
        }
        System.exit(0);
    }

    private static String state(
            BlockState state, LinkedHashMap<String, Integer> shapes, LinkedHashMap<String, Integer> faces,
            Integer supports) {
        var world = EmptyBlockGetter.INSTANCE;
        var pos = BlockPos.ZERO;
        var boxes = new StringJoiner(",", "[", "]");
        for (var box : state.getCollisionShape(world, pos).toAabbs()) {
            boxes.add("[" + box.minX + "," + box.minY + "," + box.minZ + "," + box.maxX + "," + box.maxY + "," + box.maxZ + "]");
        }
        var shape = shapes.computeIfAbsent(boxes.toString(), key -> shapes.size());
        var fluid = state.getFluidState();
        var usesShape = state.canOcclude() && state.useShapeForLightOcclusion();
        var partialFaces = usesShape ? partialFaces(state) : null;
        return new Fields()
                .add("is_air", state.isAir())
                .add("is_replaceable", state.canBeReplaced())
                .add("suffocates", state.isSuffocating(world, pos))
                .add("ticks_randomly", state.isRandomlyTicking())
                .add("ocean_floor", Heightmap.Types.OCEAN_FLOOR.isOpaque().test(state))
                .add("motion_blocking", Heightmap.Types.MOTION_BLOCKING.isOpaque().test(state))
                .add("motion_blocking_no_leaves", Heightmap.Types.MOTION_BLOCKING_NO_LEAVES.isOpaque().test(state))
                .add("water", fluid.is(FluidTags.WATER) ? fluid.getAmount() : 0)
                .add("lava", fluid.is(FluidTags.LAVA) ? fluid.getAmount() : 0)
                .add("light_emission", state.getLightEmission())
                .add("light_dampening", state.getLightDampening())
                .add("dark_faces", faces(side -> usesShape
                        && Shapes.faceShapeOccludes(state.getFaceOcclusionShape(side), Shapes.empty())))
                .add("partial_faces", partialFaces == null
                        ? null : faces.computeIfAbsent(partialFaces, key -> faces.size()))
                .add("sturdy_faces", faces(side -> state.isFaceSturdy(world, pos, side, SupportType.FULL)))
                .add("center_faces", faces(side -> state.isFaceSturdy(world, pos, side, SupportType.CENTER)))
                .add("supports", supports)
                .add("shape", shape)
                .toString();
    }

    /** A world with one block next to the origin. Everything else is air. */
    private static class Neighbor implements InvocationHandler {
        private static final Class<?>[] INTERFACES = {LevelReader.class, ScheduledTickAccess.class};
        private final Object world = Proxy.newProxyInstance(Facts.class.getClassLoader(), INTERFACES, this);
        private Direction side = Direction.DOWN;
        private BlockState state = Blocks.AIR.defaultBlockState();

        @Override
        public Object invoke(Object proxy, Method method, Object[] args) throws Throwable {
            var isNeighbor = args != null && BlockPos.ZERO.relative(side).equals(args[0]);
            var block = isNeighbor ? state : Blocks.AIR.defaultBlockState();
            return switch (method.getName()) {
                case "getBlockState" -> block;
                case "getFluidState" -> block.getFluidState();
                // Bright enough for crops and dark enough for mushrooms.
                case "getRawBrightness", "getMaxLocalRawBrightness" -> 10;
                case "getMinY" -> -64;
                case "getHeight" -> 384;
                default -> {
                    if (method.isDefault()) {
                        yield InvocationHandler.invokeDefault(proxy, method, args);
                    }
                    var type = method.getReturnType();
                    yield type == boolean.class ? (Object) false : type == int.class ? (Object) 0 : null;
                }
            };
        }

        /** The states that pass the test next to one side: the first and the last ID of every range. */
        private String find(Direction side, BlockState[] states, Predicate<Neighbor> test) {
            this.side = side;
            var ranges = new StringJoiner(",", "[", "]");
            int start = -1;
            for (int id = 0; id <= states.length; id++) {
                var isFound = false;
                if (id < states.length) {
                    state = states[id];
                    isFound = test.test(this);
                }
                if (isFound && start < 0) {
                    start = id;
                } else if (!isFound && start >= 0) {
                    ranges.add("[" + start + "," + (id - 1) + "]");
                    start = -1;
                }
            }
            return ranges.toString();
        }
    }

    /**
     * The states that a block needs next to it, at least one on any of the six sides. Null if it
     * needs none or more than one.
     */
    private static String supports(BlockState state, BlockState[] states) {
        Predicate<Neighbor> survives = neighbor -> {
            try {
                return state.canSurvive((LevelReader) neighbor.world, BlockPos.ZERO);
            } catch (ClassCastException e) {
                // Asks for a real world.
                return false;
            }
        };
        var neighbor = new Neighbor();
        if (survives.test(neighbor)) {
            return null;
        }
        var defaults = BuiltInRegistries.BLOCK.stream().map(Block::defaultBlockState).toArray(BlockState[]::new);
        var sides = new StringJoiner(",", "[", "]");
        var isFound = false;
        for (var side : Direction.values()) {
            // Few sides matter, and trying all states takes long.
            var isUsed = !neighbor.find(side, defaults, survives).equals("[]");
            sides.add(isUsed ? neighbor.find(side, states, survives) : "[]");
            isFound |= isUsed;
        }
        return isFound ? sides.toString() : null;
    }

    /** The states that fences, panes and walls connect to on the six sides. Null for other blocks. */
    private static String connections(BlockState state, BlockState[] states) {
        var block = state.getBlock();
        if (!(block instanceof FenceBlock || block instanceof IronBarsBlock || block instanceof WallBlock)) {
            return null;
        }
        var neighbor = new Neighbor();
        var sides = new StringJoiner(",", "[", "]");
        for (var side : Direction.values()) {
            var property = state.getProperties().stream()
                    .filter(p -> p.getName().equals(side.getName())).findFirst();
            sides.add(property.isEmpty() || side.getAxis() == Direction.Axis.Y
                    ? "[]"
                    : neighbor.find(side, states, world -> {
                        var changed = state.updateShape((LevelReader) world.world, (ScheduledTickAccess) world.world,
                                BlockPos.ZERO, side, BlockPos.ZERO.relative(side), world.state, RandomSource.create());
                        return !changed.getValue(property.get()).equals(state.getValue(property.get()));
                    }));
        }
        return sides.toString();
    }

    /**
     * The parts of the six faces that stop light: 16 rows with 16 bits for every face. Null if no
     * face is covered only partially.
     */
    private static String partialFaces(BlockState state) {
        var faces = new StringJoiner(",", "[", "]");
        var hasPartialFace = false;
        for (var side : Direction.values()) {
            var rows = new int[16];
            for (var box : state.getFaceOcclusionShape(side).toAabbs()) {
                var isVertical = side.getAxis() == Direction.Axis.Y;
                int firstRow = pixels(isVertical ? box.minZ : box.minY);
                int endRow = pixels(isVertical ? box.maxZ : box.maxY);
                var isAlongZ = side.getAxis() == Direction.Axis.X;
                int first = pixels(isAlongZ ? box.minZ : box.minX);
                int end = pixels(isAlongZ ? box.maxZ : box.maxX);
                for (int row = firstRow; row < endRow; row++) {
                    rows[row] |= (1 << end) - (1 << first);
                }
            }
            for (int row : rows) {
                hasPartialFace |= row != rows[0] || row != 0 && row != 0xFFFF;
            }
            faces.add(Arrays.toString(rows));
        }
        return hasPartialFace ? faces.toString() : null;
    }

    private static int pixels(double position) {
        double pixels = position * 16;
        if (pixels != Math.rint(pixels)) {
            throw new IllegalStateException("a face is not made of whole pixels");
        }
        return (int) pixels;
    }

    private static String block(Block block, Integer connections) {
        var state = block.defaultBlockState();
        var sound = state.getSoundType();
        var entity = BuiltInRegistries.BLOCK_ENTITY_TYPE.stream().filter(type -> type.isValid(state)).findFirst();
        return new Fields()
                .add("hardness", block.defaultDestroyTime())
                .add("needs_tool", state.requiresCorrectToolForDrops())
                .add("friction", block.getFriction())
                .add("item", BuiltInRegistries.ITEM.getId(block.asItem()))
                .add("loot_table", block.getLootTable().map(key -> "\"" + key.identifier() + "\"").orElse(null))
                .add("entity_type", entity.map(BuiltInRegistries.BLOCK_ENTITY_TYPE::getId).orElse(null))
                .add("falls", block instanceof FallingBlock)
                .add("connections", connections)
                .add("sound_volume", sound.getVolume())
                .add("sound_pitch", sound.getPitch())
                .add("place_sound", id(sound.getPlaceSound()))
                .add("hit_sound", id(sound.getHitSound()))
                .toString();
    }

    private static int id(SoundEvent sound) {
        return BuiltInRegistries.SOUND_EVENT.getId(sound);
    }

    /** One bit for every direction in the order down, up, north, south, west and east. */
    private static int faces(Predicate<Direction> test) {
        int bits = 0;
        for (var side : Direction.values()) {
            if (test.test(side)) {
                bits |= 1 << side.get3DDataValue();
            }
        }
        return bits;
    }

    private static class Fields {
        private final StringJoiner fields = new StringJoiner(",", "{", "}");

        Fields add(String name, Object value) {
            this.fields.add("\"" + name + "\":" + value);
            return this;
        }

        @Override
        public String toString() {
            return this.fields.toString();
        }
    }
}
