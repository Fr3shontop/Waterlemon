//! A set of places with the order of vanilla.

use super::area::Pos;

/// Returns its places in the same order as a `HashSet` of Java. Vanilla goes
/// through such sets, so the order decides which place gets which random number.
#[derive(Debug, Default)]
pub struct PlaceSet {
    /// Their number is always a power of two.
    buckets: Vec<Bucket>,
    count: usize,
}

/// The places whose hashes end with the same bits
#[derive(Debug, Default, Clone)]
struct Bucket {
    places: Vec<Pos>,
    /// Java searches in long buckets of large sets with a tree. New places then
    /// come after their parent in the tree, and the root is always the first.
    tree: Option<Tree>,
}

const FIRST_BUCKETS: usize = 16;
/// A bucket with more places makes a small set grow. In a large one, it gets a
/// tree.
const LONG_BUCKET: usize = 8;
const SMALL_SET: usize = 64;
/// A bucket with so many places loses its tree when the set grows.
const SHORT_BUCKET: usize = 6;

fn hash([x, y, z]: Pos) -> i32 {
    let hash = z.wrapping_mul(31).wrapping_add(y);
    let hash = hash.wrapping_mul(31).wrapping_add(x).cast_unsigned();
    (hash ^ (hash >> 16)).cast_signed()
}

impl PlaceSet {
    fn bucket(&self, pos: Pos) -> usize {
        hash(pos) as usize & (self.buckets.len() - 1)
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn contains(&self, pos: Pos) -> bool {
        !self.is_empty() && self.buckets[self.bucket(pos)].places.contains(&pos)
    }

    pub fn insert(&mut self, pos: Pos) {
        if self.buckets.is_empty() {
            self.buckets = vec![Bucket::default(); FIRST_BUCKETS];
        }
        let index = self.bucket(pos);
        let is_small = self.buckets.len() < SMALL_SET;
        let bucket = &mut self.buckets[index];
        if bucket.places.contains(&pos) {
            return;
        }
        bucket.insert(pos);
        self.count += 1;
        let is_long = bucket.places.len() > LONG_BUCKET;
        if is_long && !is_small && bucket.tree.is_none() {
            bucket.plant_tree();
        }
        if (is_long && is_small) || self.count > self.buckets.len() * 3 / 4 {
            self.grow();
        }
    }

    fn grow(&mut self) {
        let old_len = self.buckets.len();
        let buckets = vec![Bucket::default(); old_len * 2];
        let old = std::mem::replace(&mut self.buckets, buckets);
        for (index, bucket) in old.into_iter().enumerate() {
            let is_low = |pos: &Pos| hash(*pos) as usize & old_len == 0;
            let (low, high): (Vec<_>, Vec<_>) = bucket.places.iter().partition(|pos| is_low(pos));
            if low.is_empty() {
                self.buckets[index + old_len] = bucket;
            } else if high.is_empty() {
                self.buckets[index] = bucket;
            } else {
                for (index, places) in [(index, low), (index + old_len, high)] {
                    let has_tree = bucket.tree.is_some() && places.len() > SHORT_BUCKET;
                    self.buckets[index].places = places;
                    if has_tree {
                        self.buckets[index].plant_tree();
                    }
                }
            }
        }
    }

    /// Removes the first place.
    pub fn pop(&mut self) -> Option<Pos> {
        let mut buckets = self.buckets.iter_mut();
        let bucket = buckets.find(|bucket| !bucket.places.is_empty())?;
        self.count -= 1;
        // Java keeps the tree. That matters only if the bucket gets new places
        // later, which happens to a few leaves in a thousand chunks.
        bucket.tree = None;
        Some(bucket.places.remove(0))
    }

    pub fn iter(&self) -> impl Iterator<Item = Pos> {
        self.buckets
            .iter()
            .flat_map(|bucket| &bucket.places)
            .copied()
    }
}

impl Bucket {
    fn insert(&mut self, pos: Pos) {
        let Some(tree) = &mut self.tree else {
            self.places.push(pos);
            return;
        };
        let parent = tree.insert(pos);
        let index = self.places.iter().position(|pos| *pos == parent);
        let index = index.map_or(self.places.len(), |index| index + 1);
        self.places.insert(index, pos);
        self.move_root_to_front();
    }

    fn plant_tree(&mut self) {
        let mut tree = Tree::default();
        for pos in &self.places {
            tree.insert(*pos);
        }
        self.tree = Some(tree);
        self.move_root_to_front();
    }

    fn move_root_to_front(&mut self) {
        let root = self.tree.as_ref().map(Tree::root);
        let index = self.places.iter().position(|pos| Some(*pos) == root);
        if let Some(index) = index {
            self.places[..=index].rotate_right(1);
        }
    }
}

/// A red-black tree that is sorted by the hashes of the places. After every
/// insertion, it has the same shape as in Java.
#[derive(Debug, Clone)]
struct Tree {
    /// The first one stands for no node.
    nodes: Vec<Node>,
    root: usize,
}

#[derive(Debug, Default, Clone)]
struct Node {
    pos: Pos,
    is_red: bool,
    parent: usize,
    /// The one with the smaller hash comes first.
    children: [usize; 2],
}

const NONE: usize = 0;

impl Default for Tree {
    fn default() -> Self {
        Self {
            nodes: vec![Node::default()],
            root: NONE,
        }
    }
}

impl Tree {
    fn root(&self) -> Pos {
        self.nodes[self.root].pos
    }

    /// Returns the place that is the parent of the new one before the tree gets
    /// balanced.
    fn insert(&mut self, pos: Pos) -> Pos {
        let new = self.nodes.len();
        let (mut parent, mut side, mut next) = (NONE, 0, self.root);
        while next != NONE {
            parent = next;
            side = usize::from(hash(pos) > hash(self.nodes[parent].pos));
            next = self.nodes[parent].children[side];
        }
        self.nodes.push(Node {
            pos,
            is_red: true,
            parent,
            children: [NONE; 2],
        });
        if parent == NONE {
            self.root = new;
        } else {
            self.nodes[parent].children[side] = new;
        }
        self.balance(new);
        self.nodes[parent].pos
    }

    /// The side of its parent on which a node is
    fn side(&self, node: usize) -> usize {
        let parent = self.nodes[node].parent;
        usize::from(self.nodes[parent].children[1] == node)
    }

    /// Makes sure that no red node has a red parent.
    fn balance(&mut self, mut node: usize) {
        while self.nodes[self.nodes[node].parent].is_red {
            let mut parent = self.nodes[node].parent;
            let grandparent = self.nodes[parent].parent;
            let side = self.side(parent);
            let uncle = self.nodes[grandparent].children[1 - side];
            self.nodes[grandparent].is_red = true;
            if self.nodes[uncle].is_red {
                self.nodes[parent].is_red = false;
                self.nodes[uncle].is_red = false;
                node = grandparent;
            } else {
                if self.side(node) != side {
                    self.rotate(parent, side);
                    (node, parent) = (parent, node);
                }
                self.nodes[parent].is_red = false;
                self.rotate(grandparent, 1 - side);
            }
        }
        self.nodes[self.root].is_red = false;
    }

    /// Moves a node down to a side. Its child on the other side gets its place.
    fn rotate(&mut self, node: usize, side: usize) {
        let child = self.nodes[node].children[1 - side];
        let inner = self.nodes[child].children[side];
        let parent = self.nodes[node].parent;
        if parent == NONE {
            self.root = child;
        } else {
            let side = self.side(node);
            self.nodes[parent].children[side] = child;
        }
        self.nodes[child].parent = parent;
        self.nodes[child].children[side] = node;
        self.nodes[node].parent = child;
        self.nodes[node].children[1 - side] = inner;
        if inner != NONE {
            self.nodes[inner].parent = node;
        }
    }
}

impl FromIterator<Pos> for PlaceSet {
    fn from_iter<T: IntoIterator<Item = Pos>>(places: T) -> Self {
        let mut set = Self::default();
        for pos in places {
            set.insert(pos);
        }
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Recorded from a `HashSet` with the class `BlockPos` of vanilla
    const ORDER: [Pos; 7] = [
        [0, 64, 0],
        [16, 64, 0],
        [32, 64, 0],
        [0, 63, 1],
        [4, 64, 0],
        [2100, 12, -3000],
        [-1, 70, -5],
    ];

    #[test]
    fn places_have_the_order_of_a_set_in_java() {
        let places = [0, 4, 1, 6, 3, 5, 2, 0].map(|index| ORDER[index]);
        let mut set = places.into_iter().collect::<PlaceSet>();
        assert_eq!(set.iter().collect::<Vec<_>>(), ORDER);
        assert_eq!(set.pop(), Some(ORDER[0]));
        assert!(!set.contains(ORDER[0]) && set.contains(ORDER[1]));
        assert_eq!(set.iter().count(), 6);
    }

    #[test]
    fn a_set_with_more_than_three_quarters_grows() {
        let row = |count| (0..count).map(|x| [x * 16, 0, 0]);
        let order = |count| row(count).collect::<PlaceSet>().iter().collect::<Vec<_>>();
        assert_eq!(order(8), row(8).collect::<Vec<_>>());
        // They are all in one bucket, so the ninth makes the set grow, too.
        let expected = [0, 2, 4, 6, 8, 1, 3, 5, 7].map(|x| [x * 16, 0, 0]);
        assert_eq!(order(9), expected);
    }

    /// Recorded like `ORDER`. The numbers in front of the hash describe the
    /// places, see below.
    const PATCHES: [(i32, i32, usize, i64); 10] = [
        (9, 1, 81, 7_223_517_157_628_614_419),
        (13, 1, 90, -4_202_722_027_285_460_489),
        (13, 2, 169, 2_853_031_623_889_807_875),
        (13, 5, 169, -1_922_602_547_445_889_820),
        (17, 1, 289, 981_540_054_693_745_847),
        (17, 2, 289, -5_782_264_406_578_975_161),
        (17, 5, 90, -1_629_200_281_286_734_503),
        (21, 5, 441, 4_469_620_320_901_324_649),
        (40, 1, 1600, 2_897_398_563_839_150_816),
        (40, 5, 1600, 1_635_050_812_300_664_356),
    ];

    #[test]
    fn long_buckets_have_the_order_of_a_tree() {
        let row = (0..20).map(|x| [x * 1024, 0, 0]).collect::<PlaceSet>();
        let row = row.iter().map(|[x, ..]| x / 1024).collect::<Vec<_>>();
        assert_eq!(row[..9], [7, 3, 0, 1, 2, 4, 5, 6, 8]);
        for (width, waves, count, expected) in PATCHES {
            let places = (0..width).flat_map(|x| (0..width).map(move |z| (x, z)));
            let places = places.map(|(x, z)| [x - 40, x * z % waves, z + 7]);
            let places = places.take(count).collect::<PlaceSet>();
            let hash = places.iter().flatten().fold(0_i64, |hash, value| {
                hash.wrapping_mul(1_000_003).wrapping_add(i64::from(value))
            });
            assert_eq!(hash, expected, "{width} {waves} {count}");
        }
    }
}
