-- Independent drivers for fields of a descending, nonzero-based array.
library ieee;
use ieee.std_logic_1164.all;

entity nested_record_drivers is end;
architecture test of nested_record_drivers is
  type item is record
    flag : std_logic;
    data : std_logic_vector(7 downto 0);
  end record;
  type items is array (natural range <>) of item;
  type bundle is record
    other : std_logic;
    arr : items(3 downto 2);
  end record;
  signal hw : bundle;
  signal input : std_logic_vector(7 downto 0) := x"A5";
  signal mask : std_logic_vector(0 to 7) := (others => 'Z');
  signal enable : std_logic := '0';
  function low(x : std_logic_vector(7 downto 0)) return std_logic_vector is
  begin
    return x(3 downto 0);
  end function;
begin
  hw.other <= '1';
  hw.arr(3).flag <= enable;
  hw.arr(3).data <= input;
  -- Resolution is per scalar, even when one driver updates the whole field.
  hw.arr(3).data <= mask;
  hw.arr(2).flag <= '1';
  hw.arr(2).data <= x"3C";
  process
  begin
    wait for 1 ns;
    assert hw.arr(3).flag = '0' and low(hw.arr(3).data) = x"5" severity failure;
    enable <= '1';
    wait for 1 ns;
    assert hw.arr(3).flag = '1' and hw.arr(3).data = x"A5" severity failure;
    input <= x"67";
    wait for 1 ns;
    assert hw.arr(3).data = x"67" and hw.arr(3).flag = '1' severity failure;
    assert hw.arr(2).data = x"3C" and hw.arr(2).flag = '1' severity failure;
    assert hw.other = '1' severity failure;
    mask <= "1ZZZZZZ0";
    wait for 1 ns;
    assert hw.arr(3).data = "X110011X" severity failure;
    assert hw.arr(2).data = x"3C" severity failure;
    mask <= (others => 'Z');
    wait for 1 ns;
    assert hw.arr(3).data = x"67" severity failure;
    report "PASS";
    wait;
  end process;
end architecture;
