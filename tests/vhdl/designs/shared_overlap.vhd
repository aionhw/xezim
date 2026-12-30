-- Separate drivers of the same scalar still require resolution.
library ieee;
use ieee.std_logic_1164.all;
entity shared_overlap is end;
architecture rtl of shared_overlap is
  type field_t is record value : std_logic_vector(7 downto 0); load : std_logic; end record;
  type row_t is record f : field_t; end record;
  type rows_t is array(natural range <>) of row_t;
  type state_t is record regs : rows_t(0 to 7); end record;
  signal q : state_t;
  signal en : bit := '0';
begin
  g : for i in 0 to 7 generate
    q.regs(i).f.value <= x"00";
    q.regs(i).f.load <= '1';
  end generate;
  q.regs(0).f.value(0) <= '1' when en = '0' else 'Z';
  process begin
    wait for 1 ns;
    assert q.regs(0).f.value = "0000000X" severity failure;
    assert q.regs(1).f.value = x"00" severity failure;
    en <= '1';
    wait for 1 ns;
    assert q.regs(0).f.value = x"00" severity failure;
    report "PASS shared overlap";
    wait;
  end process;
end;
