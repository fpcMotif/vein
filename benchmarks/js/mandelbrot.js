function mandelbrot(size) {
  const maxIter = 50;
  let checksum = 0;
  for (let y = 0; y < size; y++) {
    const ci = (2.0 * y) / size - 1.0;
    let byteAcc = 0;
    let bitNum = 0;
    for (let x = 0; x < size; x++) {
      const cr = (2.0 * x) / size - 1.5;
      let zr = 0.0;
      let zi = 0.0;
      let tr = 0.0;
      let ti = 0.0;
      let escaped = false;
      for (let i = 0; i < maxIter; i++) {
        zi = 2.0 * zr * zi + ci;
        zr = tr - ti + cr;
        tr = zr * zr;
        ti = zi * zi;
        if (tr + ti > 4.0) {
          escaped = true;
          break;
        }
      }
      byteAcc = (byteAcc << 1) | (escaped ? 0 : 1);
      bitNum++;
      if (bitNum === 8) {
        checksum = (checksum + byteAcc) | 0;
        byteAcc = 0;
        bitNum = 0;
      }
    }
    if (bitNum !== 0) {
      byteAcc <<= 8 - bitNum;
      checksum = (checksum + byteAcc) | 0;
    }
  }
  return checksum;
}

const res = mandelbrot(500);
console.log("RESULT:" + res);
