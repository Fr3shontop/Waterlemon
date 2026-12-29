import java.io.PrintWriter;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Comparator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Objects;
import java.util.StringJoiner;
import java.util.function.Predicate;
import java.util.function.ToIntFunction;
import java.util.stream.Stream;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.Registry;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.tags.FluidTags;
import net.minecraft.tags.TagLoader;
import net.minecraft.util.RandomSource;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.HangingSignItem;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.StandingAndWallBlockItem;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.LevelReader;
import net.minecraft.world.level.ScheduledTickAccess;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.PathBlock;
import net.minecraft.world.level.block.FarmlandBlock;
import net.minecraft.world.level.block.DoorBlock;
import net.minecraft.world.level.block.FallingBlock;
import net.minecraft.world.level.block.FenceBlock;
import net.minecraft.world.level.block.FenceGateBlock;
import net.minecraft.world.level.block.IronBarsBlock;
import net.minecraft.world.level.block.SupportType;
import net.minecraft.world.level.block.TrapDoorBlock;
import net.minecraft.world.level.block.WallBlock;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockSetType;
import net.minecraft.world.level.block.state.properties.WoodType;
import net.minecraft.world.level.border.WorldBorder;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.material.FluidState;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.phys.shapes.CollisionContext;
import net.minecraft.world.phys.shapes.Shapes;
import sun.reflect.ReflectionFactory;

/**
 * Asks the official 26.3 server for facts about blocks and items that its reports do not contain.
 * Prints them as JSON into the file that is given as the argument.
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

        var conflicts = Arrays.stream(allStates).parallel()
                .map(state -> conflicts(state, allStates)).toArray(String[]::new);

        ToIntFunction<String> indexOf = sides -> neighbors.computeIfAbsent(sides, key -> neighbors.size());
        var level = PlacementLevel.create();
        var states = new ArrayList<String>();
        for (int id = 0; id < allStates.length; id++) {
            var state = allStates[id];
            var fields = state(state, shapes, faces)
                    .add("gives_way", state.canBeReplaced(new Placing(level, Direction.UP, false, 0, 0, 0.5)));
            if (supports[id] != null) {
                fields.add("supports", indexOf.applyAsInt(supports[id]));
            }
            if (conflicts[id] != null) {
                fields.add("conflicts", indexOf.applyAsInt(conflicts[id]));
            }
            states.add(fields.toString());
        }
        var blocks = new ArrayList<String>();
        for (Block block : BuiltInRegistries.BLOCK) {
            var connections = connections(block.defaultBlockState(), allStates);
            blocks.add(block(block, connections == null ? null : indexOf.applyAsInt(connections)));
        }
        var placements = new LinkedHashMap<String, Integer>();
        var items = new ArrayList<String>();
        for (Item item : BuiltInRegistries.ITEM) {
            items.add(item instanceof BlockItem blockItem ? blockItem(blockItem, level, placements) : "{}");
        }
        try (var out = new PrintWriter(Path.of(args[0]).toFile(), "UTF-8")) {
            out.print("{\"shapes\":[" + String.join(",\n", shapes.keySet()));
            out.print("],\n\"faces\":[" + String.join(",\n", faces.keySet()));
            out.print("],\n\"neighbors\":[" + String.join(",\n", neighbors.keySet()));
            out.print("],\n\"states\":[" + String.join(",\n", states));
            out.print("],\n\"blocks\":[" + String.join(",\n", blocks));
            out.print("],\n\"placements\":[" + String.join(",\n", placements.keySet()));
            out.print("],\n\"items\":[" + String.join(",\n", items) + "]}\n");
        }
        System.exit(0);
    }

    private static Fields state(
            BlockState state, LinkedHashMap<String, Integer> shapes, LinkedHashMap<String, Integer> faces) {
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
                .add("is_solid", state.isSolid())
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
                .add("shape", shape);
    }

    /** A world with a block at the origin and up to two next to it. Everything else is air. */
    private static class Neighbor implements InvocationHandler {
        private static final Class<?>[] INTERFACES = {LevelReader.class, ScheduledTickAccess.class};
        private final Object world = Proxy.newProxyInstance(Facts.class.getClassLoader(), INTERFACES, this);
        private final BlockState center;
        private Direction side = Direction.DOWN;
        private BlockState state = Blocks.AIR.defaultBlockState();
        private Direction otherSide = Direction.DOWN;
        private BlockState other = Blocks.AIR.defaultBlockState();

        Neighbor(BlockState center) {
            this.center = center;
        }

        @Override
        public Object invoke(Object proxy, Method method, Object[] args) throws Throwable {
            var pos = args == null ? null : args[0];
            var block = BlockPos.ZERO.equals(pos) ? center
                    : BlockPos.ZERO.relative(otherSide).equals(pos) && !other.isAir() ? other
                    : BlockPos.ZERO.relative(side).equals(pos) ? state : Blocks.AIR.defaultBlockState();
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
        var survives = survives(state);
        var neighbor = new Neighbor(state);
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

    private static Predicate<Neighbor> survives(BlockState state) {
        return neighbor -> {
            try {
                return state.canSurvive((LevelReader) neighbor.world, BlockPos.ZERO);
            } catch (ClassCastException e) {
                // Asks for a real world.
                return false;
            }
        };
    }

    /** The states that a block cannot have next to it, although it has what it needs. Null if there are none. */
    private static String conflicts(BlockState state, BlockState[] states) {
        var survives = survives(state);
        var neighbor = new Neighbor(state);
        for (var side : Direction.values()) {
            for (var support : new Block[] {Blocks.AIR, Blocks.STONE, Blocks.DIRT, Blocks.SAND}) {
                if (!survives.test(neighbor)) {
                    neighbor.otherSide = side;
                    neighbor.other = support.defaultBlockState();
                }
            }
        }
        if (!survives.test(neighbor)) {
            return null;
        }
        // Few sides matter, and trying all states takes long.
        var usual = new BlockState[] {Blocks.STONE.defaultBlockState(), Blocks.LAVA.defaultBlockState()};
        var sides = new StringJoiner(",", "[", "]");
        var isFound = false;
        for (var side : Direction.values()) {
            var isUsed = side != neighbor.otherSide && !neighbor.find(side, usual, survives.negate()).equals("[]");
            sides.add(isUsed ? neighbor.find(side, states, survives.negate()) : "[]");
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
        var neighbor = new Neighbor(state);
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

    /** A world in which a player places a block. */
    private static class PlacementLevel extends ServerLevel {
        /** Which blocks exist next to the new one. */
        private enum Around { FREE_ABOVE, ALL, ONLY_BELOW, IN_WATER, ONLY_CLICKED, WITHOUT_CLICKED, NOTHING }

        private BlockState base;
        private Around around;
        private BlockPos target;
        private boolean isOnCeiling;
        private boolean isWet;

        private PlacementLevel() {
            super(null, null, null, null, null, null, false, 0, null, false);
        }

        /** The constructor of a level needs a whole server, so it does not run. */
        static PlacementLevel create() throws ReflectiveOperationException {
            var level = (PlacementLevel) ReflectionFactory.getReflectionFactory()
                    .newConstructorForSerialization(PlacementLevel.class, Object.class.getDeclaredConstructor())
                    .newInstance();
            level.base = Blocks.STONE.defaultBlockState();
            level.around = Around.ALL;
            level.target = BlockPos.ZERO.above();
            return level;
        }

        @Override
        public BlockState getBlockState(BlockPos pos) {
            var isBase = switch (around) {
                case FREE_ABOVE -> pos.distManhattan(target) == 1 && (isOnCeiling || !pos.equals(target.above()));
                case ALL, IN_WATER -> pos.distManhattan(target) == 1;
                case ONLY_BELOW -> pos.equals(target.below());
                case WITHOUT_CLICKED -> pos.distManhattan(target) == 1 && !pos.equals(BlockPos.ZERO);
                case ONLY_CLICKED -> pos.equals(BlockPos.ZERO);
                case NOTHING -> false;
            };
            var other = around == Around.IN_WATER || isWet && pos.equals(target) ? Blocks.WATER : Blocks.AIR;
            return isBase ? base : other.defaultBlockState();
        }

        @Override
        public FluidState getFluidState(BlockPos pos) {
            return getBlockState(pos).getFluidState();
        }

        @Override
        public BlockEntity getBlockEntity(BlockPos pos) {
            return null;
        }

        @Override
        public List<Entity> getEntities(Entity except, AABB area, Predicate<? super Entity> selector) {
            return List.of();
        }

        @Override
        public int getMaxLocalRawBrightness(BlockPos pos, int skyDarkening) {
            return 10;
        }

        @Override
        public int getRawBrightness(BlockPos pos, int skyDarkening) {
            return 10;
        }

        @Override
        public RandomSource getRandom() {
            return RandomSource.create(0);
        }

        @Override
        public WorldBorder getWorldBorder() {
            return new WorldBorder();
        }

        @Override
        public boolean isUnobstructed(BlockState state, BlockPos pos, CollisionContext context) {
            return true;
        }

        @Override
        public void scheduleTick(BlockPos pos, Block block, int delay) {}

        @Override
        public int getMinY() {
            return -64;
        }

        @Override
        public int getHeight() {
            return 384;
        }
    }

    /**
     * A click by somebody who looks in the given direction, on the block at the origin or on one that
     * makes room for the new block.
     */
    private static class Placing extends BlockPlaceContext {
        private final float yaw;
        private final float pitch;

        Placing(PlacementLevel level, Direction side, boolean replacesClicked, float yaw, float pitch, double height) {
            var clicked = replacesClicked ? BlockPos.ZERO.relative(side) : BlockPos.ZERO;
            var x = 0.5 + side.getStepX() * 0.5;
            var y = side.getAxis() == Direction.Axis.Y ? 0.5 + side.getStepY() * 0.5 : height;
            var z = 0.5 + side.getStepZ() * 0.5;
            super(level, null, InteractionHand.MAIN_HAND, ItemStack.EMPTY,
                    new BlockHitResult(new Vec3(x, y, z).add(Vec3.atLowerCornerOf(clicked)), side, clicked, false));
            this.yaw = yaw;
            this.pitch = pitch;
            this.replaceClicked = replacesClicked;
        }

        @Override
        public Direction getHorizontalDirection() {
            return Direction.fromYRot(yaw);
        }

        @Override
        public Direction getNearestLookingVerticalDirection() {
            return pitch < 0 ? Direction.UP : Direction.DOWN;
        }

        @Override
        public Direction getNearestLookingDirection() {
            return nearest()[0];
        }

        @Override
        public Direction[] getNearestLookingDirections() {
            if (replaceClicked) {
                return nearest();
            }
            var towardsBlock = getClickedFace().getOpposite();
            var others = Arrays.stream(nearest()).filter(direction -> direction != towardsBlock);
            return Stream.concat(Stream.of(towardsBlock), others).toArray(Direction[]::new);
        }

        private Direction[] nearest() {
            var look = Vec3.directionFromRotation(pitch, yaw);
            return Arrays.stream(Direction.values())
                    .sorted(Comparator.comparingDouble(direction -> -look.dot(direction.getUnitVec3())))
                    .toArray(Direction[]::new);
        }

        @Override
        public boolean isSecondaryUseActive() {
            return false;
        }

        @Override
        public float getRotation() {
            return yaw;
        }
    }

    /** What an item places. The names of the fields are those of the generated table. */
    private static String blockItem(
            BlockItem item, PlacementLevel level, LinkedHashMap<String, Integer> placements) throws Exception {
        var block = item.getBlock();
        var fields = new Fields().add("block", BuiltInRegistries.BLOCK.getId(block));
        var usual = Stream.of(Blocks.STONE, Blocks.DIRT, Blocks.SAND);
        for (var base : Stream.concat(usual, BuiltInRegistries.BLOCK.stream()).toList()) {
            for (var around : PlacementLevel.Around.values()) {
                level.base = base.defaultBlockState();
                level.around = around;
                var states = placedStates(item, level);
                if (states.stream().allMatch(Objects::isNull)) {
                    continue;
                }
                level.isWet = true;
                var needsDryPlace = placedStates(item, level).stream().allMatch(Objects::isNull);
                level.isWet = false;
                fields.add("needs_dry_place", needsDryPlace);
                // Farmland becomes dirt below other blocks, but that does not depend on the click.
                if (states.stream().allMatch(state -> state == block.defaultBlockState())
                        || block instanceof FarmlandBlock || block instanceof PathBlock
                        || connections(block.defaultBlockState(), new BlockState[0]) != null) {
                    return fields.toString();
                }
                level.around = PlacementLevel.Around.NOTHING;
                var needsSupport = item instanceof StandingAndWallBlockItem
                        || placedStates(item, level).stream().allMatch(Objects::isNull);
                level.around = PlacementLevel.Around.WITHOUT_CLICKED;
                var triesAllSides = needsSupport && placedStates(item, level).stream().anyMatch(Objects::nonNull);
                if (triesAllSides) {
                    // The table says what the block does with a support on one side only.
                    level.around = PlacementLevel.Around.ONLY_CLICKED;
                    states = placedStates(item, level);
                }
                if (item instanceof StandingAndWallBlockItem && !(item instanceof HangingSignItem)) {
                    // Nothing below a block holds on to it.
                    states.subList(0, states.size() / 12).replaceAll(state -> null);
                }
                var other = states.stream().filter(state -> state != null && !state.is(block)).findFirst();
                other.ifPresent(state -> fields.add("other_block", BuiltInRegistries.BLOCK.getId(state.getBlock())));
                var table = states.stream().map(state -> state == null ? "null" : placedState(state, block)).toList();
                fields.add("placement", placements.computeIfAbsent(table.toString(), key -> placements.size()));
                return fields.add("tries_all_sides", triesAllSides).toString();
            }
        }
        throw new IllegalStateException(item + " cannot be placed anywhere");
    }

    /**
     * The states of a new block next to the clicked one and instead of it, for all six sides of the
     * clicked block, for a player who looks to the south, west, north and east, up, slightly up,
     * slightly down and down, and who clicks on the lower and on the upper half of the side.
     */
    private static List<BlockState> placedStates(BlockItem item, PlacementLevel level) throws Exception {
        var method = BlockItem.class.getDeclaredMethod("getPlacementState", BlockPlaceContext.class);
        method.setAccessible(true);
        var states = new ArrayList<BlockState>();
        for (var replacesClicked : new boolean[] {false, true}) {
            for (var side : Direction.values()) {
                level.target = BlockPos.ZERO.relative(side);
                level.isOnCeiling = side == Direction.DOWN;
                for (float yaw : new float[] {5, 95, 185, 275}) {
                    for (float pitch : new float[] {-80, -10, 10, 80}) {
                        for (double height : new double[] {0.25, 0.75}) {
                            var click = new Placing(level, side, replacesClicked, yaw, pitch, height);
                            states.add((BlockState) method.invoke(item, click));
                        }
                    }
                }
            }
        }
        return states;
    }

    /** The position in the list of the block's states. Those of the other block are negative and start at -1. */
    private static String placedState(BlockState state, Block block) {
        int position = state.getBlock().getStateDefinition().getPossibleStates().indexOf(state);
        return String.valueOf(state.is(block) ? position : -1 - position);
    }

    /** The sounds of opening and closing, if a hand is enough for that. Otherwise null. */
    private static String openSounds(Block block) throws ReflectiveOperationException {
        var owner = block instanceof DoorBlock ? DoorBlock.class
                : block instanceof TrapDoorBlock ? TrapDoorBlock.class
                : block instanceof FenceGateBlock ? FenceGateBlock.class : null;
        if (owner == null) {
            return null;
        }
        var field = owner.getDeclaredField("type");
        field.setAccessible(true);
        var sounds = switch (field.get(block)) {
            case WoodType type -> List.of(type.fenceGateOpen(), type.fenceGateClose());
            case BlockSetType type when !type.canOpenByHand() -> null;
            case BlockSetType type when owner == DoorBlock.class -> List.of(type.doorOpen(), type.doorClose());
            case BlockSetType type -> List.of(type.trapdoorOpen(), type.trapdoorClose());
            default -> throw new IllegalStateException("unknown type of " + block);
        };
        return sounds == null ? null : sounds.stream().map(Facts::id).toList().toString();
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

    private static String block(Block block, Integer connections) throws ReflectiveOperationException {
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
                .add("open_sounds", openSounds(block))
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
