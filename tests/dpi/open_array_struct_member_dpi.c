#include "svdpi.h"

/* 100 * number of elements + the sum of the elements */
int oa_struct_total(const svOpenArrayHandle h) {
  int i, sum = 0;
  for (i = svLow(h, 1); i <= svHigh(h, 1); i++) sum += *(int *)svGetArrElemPtr1(h, i);
  return svSize(h, 1) * 100 + sum;
}

/* 10 * i + j, for a[i][j] */
int oa_struct_corner(const svOpenArrayHandle h) {
  return *(int *)svGetArrElemPtr2(h, svRight(h, 1), svRight(h, 2)) * 100 + svSize(h, 1) * 10 + svSize(h, 2);
}

void oa_struct_fill(const svOpenArrayHandle h) {
  int i;
  for (i = svLow(h, 1); i <= svHigh(h, 1); i++) *(int *)svGetArrElemPtr1(h, i) = 10 + i;
}
