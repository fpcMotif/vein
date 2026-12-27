// CLBG binary-trees depth 14 (object allocation & GC pressure)
function TreeNode(left, right) {
  this.left = left;
  this.right = right;
}

function bottomUpTree(depth) {
  if (depth > 0) {
    return new TreeNode(bottomUpTree(depth - 1), bottomUpTree(depth - 1));
  }
  return new TreeNode(null, null);
}

function itemCheck(node) {
  if (node.left === null) return 1;
  return 1 + itemCheck(node.left) + itemCheck(node.right);
}

const minDepth = 4;
const maxDepth = 14;
const stretchDepth = maxDepth + 1;

let checksum = itemCheck(bottomUpTree(stretchDepth));
const longLivedTree = bottomUpTree(maxDepth);

for (let depth = minDepth; depth <= maxDepth; depth += 2) {
  const iterations = 1 << (maxDepth - depth + minDepth);
  let check = 0;
  for (let i = 1; i <= iterations; i++) {
    check += itemCheck(bottomUpTree(depth));
  }
  checksum += check;
}
checksum += itemCheck(longLivedTree);
console.log("RESULT:" + checksum);
